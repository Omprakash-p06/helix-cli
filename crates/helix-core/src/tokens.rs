use crate::ChatMessage;
use crate::network::CheckedRequest;
use reqwest::Client as HttpClient;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tiktoken_rs::{CoreBPE, cl100k_base};

static BPE_TOKENIZER: OnceLock<Option<CoreBPE>> = OnceLock::new();

fn get_bpe_tokenizer() -> Option<&'static CoreBPE> {
    BPE_TOKENIZER.get_or_init(|| cl100k_base().ok()).as_ref()
}

#[derive(Debug, Serialize, Deserialize)]
struct TokenizeRequest<'a> {
    content: &'a str,
}

#[derive(Debug, Serialize, Deserialize)]
struct TokenizeResponse {
    tokens: Vec<u32>,
}

/// Thread-safe in-process LRU cache for token counts.
/// Cache lookup is O(1) in map, O(capacity) on hit for LRU queue update (negligible for cap=256).
#[derive(Debug)]
struct TokenLruCache {
    capacity: usize,
    map: HashMap<u64, usize>,
    order: VecDeque<u64>,
}

impl TokenLruCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            map: HashMap::with_capacity(capacity),
            order: VecDeque::with_capacity(capacity),
        }
    }

    fn get(&mut self, key: u64) -> Option<usize> {
        if let Some(&val) = self.map.get(&key) {
            // Move key to back of LRU queue
            if let Some(pos) = self.order.iter().position(|&k| k == key) {
                self.order.remove(pos);
                self.order.push_back(key);
            }
            Some(val)
        } else {
            None
        }
    }

    fn insert(&mut self, key: u64, value: usize) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.map.entry(key) {
            e.insert(value);
            if let Some(pos) = self.order.iter().position(|&k| k == key) {
                self.order.remove(pos);
                self.order.push_back(key);
            }
            return;
        }

        while self.map.len() >= self.capacity {
            match self.order.pop_front() {
                Some(oldest) => {
                    self.map.remove(&oldest);
                }
                None => break,
            }
        }

        self.map.insert(key, value);
        self.order.push_back(key);
    }
}

/// Unified TokenCounter facade providing exact model-specific token counts
/// with LRU caching and resilient fallback.
#[derive(Debug)]
pub struct TokenCounter {
    client: HttpClient,
    tokenize_url: String,
    cache: Mutex<TokenLruCache>,
    fallback_count: AtomicUsize,
}

impl TokenCounter {
    /// Create a new TokenCounter targeting the model server base URL.
    pub fn new(base_url: &str) -> Self {
        let raw_base = base_url.trim_end_matches('/');
        let root_base = raw_base.strip_suffix("/v1").unwrap_or(raw_base);
        let tokenize_url = format!("{}/tokenize", root_base);

        let client = HttpClient::builder()
            .timeout(Duration::from_millis(200))
            .build()
            .unwrap_or_else(|_| HttpClient::new());

        Self {
            client,
            tokenize_url,
            cache: Mutex::new(TokenLruCache::new(256)),
            fallback_count: AtomicUsize::new(0),
        }
    }

    /// Hash text for LRU cache lookup (using std DefaultHasher).
    fn hash_text(text: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hasher);
        hasher.finish()
    }

    /// Fallback token counter using cached cl100k_base, with defensive character estimation.
    pub fn count_tokens_fallback(text: &str) -> usize {
        if let Some(bpe) = get_bpe_tokenizer() {
            bpe.encode_with_special_tokens(text).len()
        } else {
            text.len() / 4
        }
    }

    /// Counts tokens for an arbitrary text string.
    /// Checks LRU cache -> queries llama-server `/tokenize` -> falls back to cl100k.
    pub async fn count_tokens(&self, text: &str) -> usize {
        if text.is_empty() {
            return 0;
        }

        let hash = Self::hash_text(text);

        // 1. Check LRU cache
        if let Some(count) = self.cache.lock().ok().and_then(|mut c| c.get(hash)) {
            return count;
        }

        // 2. Query llama-server /tokenize endpoint
        let count = match self
            .client
            .post(&self.tokenize_url)
            .json(&TokenizeRequest { content: text })
            .send_checked()
            .await
        {
            Ok(res) if res.status().is_success() => match res.json::<TokenizeResponse>().await {
                Ok(data) => data.tokens.len(),
                Err(_) => {
                    self.fallback_count.fetch_add(1, Ordering::Relaxed);
                    Self::count_tokens_fallback(text)
                }
            },
            _ => {
                self.fallback_count.fetch_add(1, Ordering::Relaxed);
                Self::count_tokens_fallback(text)
            }
        };

        // 3. Insert into LRU cache
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(hash, count);
        }

        count
    }

    /// Synchronous token count using LRU cache or local fallback (for non-async contexts like apply_budget).
    pub fn count_tokens_sync(&self, text: &str) -> usize {
        if text.is_empty() {
            return 0;
        }
        let hash = Self::hash_text(text);
        if let Some(count) = self.cache.lock().ok().and_then(|mut c| c.get(hash)) {
            return count;
        }
        let count = Self::count_tokens_fallback(text);
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(hash, count);
        }
        count
    }

    /// Evaluates total token count for a slice of ChatMessages.
    pub async fn count_message_tokens(&self, messages: &[ChatMessage]) -> usize {
        let mut total = 0;
        for msg in messages {
            total += self.count_tokens(&msg.role).await;
            if let Some(content) = &msg.content {
                total += self.count_tokens(content).await;
            }
            total += 5; // Structural framing overhead
        }
        total + 10
    }

    /// Returns the number of times fallback counting was invoked.
    pub fn fallback_invocations(&self) -> usize {
        self.fallback_count.load(Ordering::Relaxed)
    }
}

// Backward-compatible standalone functions calling fallback
pub fn count_tokens(text: &str) -> usize {
    TokenCounter::count_tokens_fallback(text)
}

pub fn count_message_tokens(messages: &[ChatMessage]) -> usize {
    let mut total = 0;
    for msg in messages {
        total += count_tokens(&msg.role);
        if let Some(content) = &msg.content {
            total += count_tokens(content);
        }
        total += 5;
    }
    total + 10
}
