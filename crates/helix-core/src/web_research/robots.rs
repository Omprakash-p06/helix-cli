//! RFC 9309 `robots.txt` parsing, per-host caching, and concurrency limiting.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, RwLock, Semaphore};

const MAX_CONCURRENT_PER_HOST: usize = 2;
const ROBOTS_TTL: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, PartialEq, Eq)]
enum RuleKind {
    Allow,
    Disallow,
}

#[derive(Debug, Clone)]
struct Rule {
    kind: RuleKind,
    pattern: String,
}

/// Parsed RFC 9309 rules for a single host.
#[derive(Debug, Clone, Default)]
pub struct RobotsRules {
    rules: Vec<Rule>,
    pub crawl_delay_secs: Option<u64>,
}

impl RobotsRules {
    /// Parse a `robots.txt` document for `HelixBot` (falling back to `*`).
    pub fn parse(body: &str) -> Self {
        let mut helix_rules = Vec::new();
        let mut star_rules = Vec::new();
        let mut helix_delay = None;
        let mut star_delay = None;

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Group {
            None,
            Helix,
            Star,
            Other,
        }

        let mut active = Group::None;
        let mut saw_directive = false;

        for raw_line in body.lines() {
            let line = raw_line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once(':') else {
                continue;
            };
            let key = raw_key.trim().to_ascii_lowercase();
            let val = raw_val.trim();

            if key == "user-agent" {
                if saw_directive {
                    active = Group::None;
                    saw_directive = false;
                }
                let ua = val.to_ascii_lowercase();
                if ua == "helixbot" || ua == "helix" {
                    active = Group::Helix;
                } else if ua == "*" && active != Group::Helix {
                    active = Group::Star;
                } else if active == Group::None {
                    active = Group::Other;
                }
                continue;
            }

            saw_directive = true;
            let (target_rules, target_delay) = match active {
                Group::Helix => (&mut helix_rules, &mut helix_delay),
                Group::Star => (&mut star_rules, &mut star_delay),
                Group::None | Group::Other => continue,
            };

            match key.as_str() {
                "allow" if !val.is_empty() => target_rules.push(Rule {
                    kind: RuleKind::Allow,
                    pattern: val.to_string(),
                }),
                "disallow" if !val.is_empty() => target_rules.push(Rule {
                    kind: RuleKind::Disallow,
                    pattern: val.to_string(),
                }),
                "crawl-delay" => {
                    if let Ok(secs) = val.parse::<u64>() {
                        *target_delay = Some(secs.min(30));
                    }
                }
                _ => {}
            }
        }

        if !helix_rules.is_empty() || helix_delay.is_some() {
            Self {
                rules: helix_rules,
                crawl_delay_secs: helix_delay,
            }
        } else {
            Self {
                rules: star_rules,
                crawl_delay_secs: star_delay,
            }
        }
    }

    /// Evaluate RFC 9309 longest-match precedence for a URL path + optional query.
    pub fn is_allowed(&self, path_and_query: &str) -> bool {
        let mut best_len = 0usize;
        let mut best_allow = true;

        for rule in &self.rules {
            if pattern_matches(&rule.pattern, path_and_query) {
                let len = rule.pattern.len();
                if len > best_len || (len == best_len && rule.kind == RuleKind::Allow) {
                    best_len = len;
                    best_allow = rule.kind == RuleKind::Allow;
                }
            }
        }

        best_allow
    }
}

fn pattern_matches(pattern: &str, path: &str) -> bool {
    let anchored_end = pattern.ends_with('$');
    let body = pattern.strip_suffix('$').unwrap_or(pattern);
    if !body.contains('*') {
        return if anchored_end {
            path == body
        } else {
            path.starts_with(body)
        };
    }

    let parts: Vec<&str> = body.split('*').collect();
    let mut cursor = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 {
            if !path.starts_with(part) {
                return false;
            }
            cursor = part.len();
        } else if let Some(pos) = path[cursor..].find(part) {
            cursor += pos + part.len();
        } else {
            return false;
        }
    }
    if anchored_end {
        if let Some(last) = parts.last()
            && !last.is_empty()
        {
            return path.ends_with(last);
        }
        cursor == path.len()
    } else {
        true
    }
}

#[derive(Debug, Clone)]
struct CachedRobots {
    fetched_at: Instant,
    rules: RobotsRules,
}

static ROBOTS_CACHE: OnceLock<RwLock<HashMap<String, CachedRobots>>> = OnceLock::new();
static HOST_SEMAPHORES: OnceLock<RwLock<HashMap<String, Arc<Semaphore>>>> = OnceLock::new();

fn robots_cache() -> &'static RwLock<HashMap<String, CachedRobots>> {
    ROBOTS_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn host_semaphores() -> &'static RwLock<HashMap<String, Arc<Semaphore>>> {
    HOST_SEMAPHORES.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Look up cached `robots.txt` rules for a host origin if still fresh.
pub async fn cached_rules(origin: &str) -> Option<RobotsRules> {
    let guard = robots_cache().read().await;
    let entry = guard.get(origin)?;
    (entry.fetched_at.elapsed() < ROBOTS_TTL).then(|| entry.rules.clone())
}

/// Store parsed `robots.txt` rules for a host origin.
pub async fn store_rules(origin: String, rules: RobotsRules) {
    let mut guard = robots_cache().write().await;
    guard.insert(
        origin,
        CachedRobots {
            fetched_at: Instant::now(),
            rules,
        },
    );
}

/// Acquire a per-host concurrency permit (max 2 concurrent requests per host).
pub async fn acquire_host_permit(host: &str) -> anyhow::Result<OwnedSemaphorePermit> {
    let key = host.to_ascii_lowercase();
    let sem = {
        let guard = host_semaphores().read().await;
        guard.get(&key).cloned()
    };
    let sem = match sem {
        Some(existing) => existing,
        None => {
            let mut guard = host_semaphores().write().await;
            Arc::clone(
                guard
                    .entry(key)
                    .or_insert_with(|| Arc::new(Semaphore::new(MAX_CONCURRENT_PER_HOST))),
            )
        }
    };
    sem.acquire_owned()
        .await
        .map_err(|err| anyhow::anyhow!("host concurrency limiter closed: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_longest_match_and_wildcard_precedence() {
        let doc = "\
User-agent: *
Disallow: /private/
Allow: /private/public-doc
Disallow: /*.pdf$
Crawl-delay: 2
";
        let rules = RobotsRules::parse(doc);
        assert!(!rules.is_allowed("/private/secret"));
        assert!(rules.is_allowed("/private/public-doc"));
        assert!(!rules.is_allowed("/files/report.pdf"));
        assert!(rules.is_allowed("/files/report.pdf?view=html"));
        assert_eq!(rules.crawl_delay_secs, Some(2));
    }

    #[test]
    fn helixbot_group_overrides_wildcard() {
        let doc = "\
User-agent: *
Disallow: /

User-agent: HelixBot
Allow: /docs/
Disallow: /admin/
";
        let rules = RobotsRules::parse(doc);
        assert!(rules.is_allowed("/docs/guide"));
        assert!(!rules.is_allowed("/admin/panel"));
    }
}
