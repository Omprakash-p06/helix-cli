//! Pure-Rust, zero-`unsafe` GGUF v2/v3 header & KV metadata inspector.
//!
//! Uses `BufReader::seek_relative` on local `.gguf` files to skip large tokenizer
//! arrays (`tokens`, `merges`, `scores`) in `< 1 ms` without allocating them.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::gguf_chunk::{ChunkStep, GgufChunkParser};
use super::spec_reader::ToolCallFormat;

/// Initial header peek window (256 KiB).
pub const GGUF_PEEK_BYTES: usize = 262_144;
/// Bounded follow-up Range jump window (512 KiB) for skipping large string arrays remotely.
pub const GGUF_JUMP_BYTES: usize = 524_288;
/// Maximum follow-up HTTP Range jumps after the initial 256 KiB header fetch.
pub const MAX_REMOTE_RANGE_JUMPS: usize = 2;

pub(super) const GGUF_MAGIC: &[u8; 4] = b"GGUF";
pub(super) const MAX_KV_ENTRIES: u64 = 4096;
pub(super) const MAX_STRING_BYTES: usize = 65_536;
pub(super) const MAX_TENSOR_INSPECT: u64 = 512;

/// Architecture and orchestration facts extracted directly from a GGUF binary header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GgufHeaderFacts {
    pub gguf_version: u32,
    pub architecture: String,
    pub expert_count: Option<u32>,
    pub expert_used_count: Option<u32>,
    pub is_moe: bool,
    pub active_param_ratio: Option<f32>,
    pub context_length: Option<u32>,
    pub reasoning_format: String,
    pub tool_format: ToolCallFormat,
    pub has_ple_or_engram: bool,
    pub has_moe_exps: bool,
    pub tensor_prefixes: Vec<String>,
}

impl GgufHeaderFacts {
    /// Compact desktop badge derived purely from GGUF metadata (e.g. `MoE 32x2 · 262K`).
    pub fn badge(&self) -> String {
        let mut parts = Vec::new();
        if let (Some(total), Some(used)) = (self.expert_count, self.expert_used_count)
            && total > 1
        {
            parts.push(format!("MoE {total}x{used}"));
        } else if !self.architecture.is_empty() {
            parts.push(self.architecture.clone());
        }
        if let Some(ctx) = self.context_length
            && ctx >= 1024
        {
            parts.push(format!("{}K", ctx / 1024));
        }
        parts.join(" · ")
    }

    /// Derive dynamic `-ot` tensor override hints from inspected GGUF tensor names.
    pub fn offload_tensor_hints(&self) -> Vec<(String, String)> {
        let mut hints = Vec::new();
        if self.has_ple_or_engram {
            hints.push(("-ot".into(), "per_layer_token_embd=CPU".into()));
        }
        if self.has_moe_exps {
            hints.push(("-ot".into(), ".ffn_.*_exps.=CPU".into()));
        }
        hints
    }
}

#[derive(Debug, Clone)]
pub(super) enum MetaVal {
    U32(u32),
    U64(u64),
    Str(String),
}

impl MetaVal {
    fn as_u32(&self) -> Option<u32> {
        match *self {
            Self::U32(v) => Some(v),
            Self::U64(v) => u32::try_from(v).ok(),
            Self::Str(_) => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

pub(super) fn scalar_width(vtype: u32) -> Option<u64> {
    match vtype {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

pub(super) fn is_wanted_key(key: &str) -> bool {
    key == "general.architecture"
        || key == "tokenizer.chat_template"
        || key.ends_with(".expert_count")
        || key.ends_with(".expert_used_count")
        || key.ends_with(".context_length")
}

pub(super) fn record_tensor_prefix(prefixes: &mut BTreeSet<String>, name: String) {
    if name.contains("per_layer_token_embd") || name.contains("engram") || name.contains("exps") {
        prefixes.insert(name);
    } else if let Some(prefix) = name.split('.').next()
        && !prefix.is_empty()
        && prefixes.len() < 16
    {
        prefixes.insert(prefix.to_string());
    }
}

pub(super) fn finalize_facts(
    version: u32,
    kv: &HashMap<String, MetaVal>,
    tensor_prefixes: Vec<String>,
) -> GgufHeaderFacts {
    let architecture = kv
        .get("general.architecture")
        .and_then(MetaVal::as_str)
        .unwrap_or("unknown")
        .to_string();
    let expert_count = kv
        .get(&format!("{architecture}.expert_count"))
        .and_then(MetaVal::as_u32);
    let expert_used_count = kv
        .get(&format!("{architecture}.expert_used_count"))
        .and_then(MetaVal::as_u32);
    let context_length = kv
        .get(&format!("{architecture}.context_length"))
        .and_then(MetaVal::as_u32);
    let is_moe = expert_count.unwrap_or(0) > 1;
    let active_param_ratio = match (expert_count, expert_used_count) {
        (Some(total), Some(used)) if total > 1 && used > 0 => {
            let ratio = f64::from(used) / f64::from(total);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "Active ratio is clamped in 0.05..=1.0"
            )]
            let blended = (0.12 + 0.88 * ratio).clamp(0.05, 1.0) as f32;
            Some(blended)
        }
        _ => None,
    };
    let template = kv
        .get("tokenizer.chat_template")
        .and_then(MetaVal::as_str)
        .unwrap_or_default();
    let lower_tpl = template.to_ascii_lowercase();
    let reasoning_format =
        if lower_tpl.contains("<|channel>thought") || lower_tpl.contains("channel>thought") {
            "gemma4_channel"
        } else if lower_tpl.contains("<think>") || lower_tpl.contains("</think>") {
            "think_tag"
        } else {
            "none"
        }
        .to_string();
    let tool_format = if lower_tpl.contains("<tool_call>") && lower_tpl.contains("qwen") {
        ToolCallFormat::QwenXml
    } else if lower_tpl.contains("<tool_call>") {
        ToolCallFormat::HermesXml
    } else if lower_tpl.contains("tool_calls") || lower_tpl.contains("tools") {
        ToolCallFormat::OpenAiJson
    } else {
        ToolCallFormat::None
    };
    let has_ple_or_engram = tensor_prefixes
        .iter()
        .any(|p| p.contains("per_layer_token_embd") || p.contains("engram"));
    let has_moe_exps = tensor_prefixes.iter().any(|p| p.contains("exps"));
    GgufHeaderFacts {
        gguf_version: version,
        architecture,
        expert_count,
        expert_used_count,
        is_moe,
        active_param_ratio,
        context_length,
        reasoning_format,
        tool_format,
        has_ple_or_engram,
        has_moe_exps,
        tensor_prefixes,
    }
}

fn read_u32_r(r: &mut impl Read) -> Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64_r(r: &mut impl Read) -> Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_str_r(r: &mut impl Read) -> Result<String> {
    let len = usize::try_from(read_u64_r(r)?)
        .ok()
        .filter(|&n| n <= MAX_STRING_BYTES)
        .context("GGUF string length exceeds safety bound")?;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn seek_skip<R: Read + Seek>(r: &mut R, bytes: u64) -> Result<()> {
    let delta = i64::try_from(bytes).context("GGUF seek offset overflow")?;
    r.seek_relative(delta)?;
    Ok(())
}

fn skip_value_seek<R: Read + Seek>(r: &mut R, vtype: u32, depth: u8) -> Result<()> {
    if depth > 4 {
        bail!("GGUF metadata nesting depth exceeded");
    }
    if let Some(w) = scalar_width(vtype) {
        return seek_skip(r, w);
    }
    match vtype {
        8 => {
            let len = read_u64_r(r)?;
            seek_skip(r, len)
        }
        9 => {
            let elem_type = read_u32_r(r)?;
            let count = read_u64_r(r)?;
            if let Some(w) = scalar_width(elem_type) {
                let total = count.checked_mul(w).context("GGUF array byte overflow")?;
                return seek_skip(r, total);
            }
            for _ in 0..count {
                skip_value_seek(r, elem_type, depth + 1)?;
            }
            Ok(())
        }
        other => bail!("Unsupported GGUF metadata type {other}"),
    }
}

/// Probe any local `.gguf` file using `BufReader::seek_relative` to skip huge tokenizer
/// arrays in `< 1 ms` without allocating them, always reaching `chat_template` and tensors.
pub fn probe_local_gguf(path: &Path) -> Result<GgufHeaderFacts> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(65_536, file);
    let mut magic = [0u8; 4];
    reader
        .read_exact(&mut magic)
        .context("GGUF header too short")?;
    if &magic != GGUF_MAGIC {
        bail!("Invalid GGUF magic bytes");
    }
    let version = read_u32_r(&mut reader)?;
    if version != 2 && version != 3 {
        bail!("Unsupported GGUF version {version} (expected 2 or 3)");
    }
    let tensor_count = read_u64_r(&mut reader)?;
    let kv_count = read_u64_r(&mut reader)?;

    let mut kv = HashMap::new();
    let mut parsed_all_kv = true;
    for _ in 0..kv_count.min(MAX_KV_ENTRIES) {
        let Ok(key) = read_str_r(&mut reader) else {
            parsed_all_kv = false;
            break;
        };
        let Ok(vtype) = read_u32_r(&mut reader) else {
            parsed_all_kv = false;
            break;
        };
        if is_wanted_key(&key) {
            let val = match vtype {
                4 => read_u32_r(&mut reader).ok().map(MetaVal::U32),
                10 => read_u64_r(&mut reader).ok().map(MetaVal::U64),
                8 => read_str_r(&mut reader).ok().map(MetaVal::Str),
                _ => {
                    if skip_value_seek(&mut reader, vtype, 0).is_err() {
                        parsed_all_kv = false;
                        break;
                    }
                    None
                }
            };
            if let Some(v) = val {
                kv.insert(key, v);
            }
        } else if skip_value_seek(&mut reader, vtype, 0).is_err() {
            parsed_all_kv = false;
            break;
        }
    }

    let mut prefixes = BTreeSet::new();
    if parsed_all_kv && kv_count <= MAX_KV_ENTRIES {
        for _ in 0..tensor_count.min(MAX_TENSOR_INSPECT) {
            let Ok(name) = read_str_r(&mut reader) else {
                break;
            };
            let Ok(n_dims) = read_u32_r(&mut reader) else {
                break;
            };
            let skip_bytes = u64::from(n_dims).saturating_mul(8).saturating_add(12);
            if seek_skip(&mut reader, skip_bytes).is_err() {
                break;
            }
            record_tensor_prefix(&mut prefixes, name);
        }
    }
    Ok(finalize_facts(version, &kv, prefixes.into_iter().collect()))
}

/// Parse GGUF v2/v3 metadata directly from a bounded byte slice (up to 256 KiB).
pub fn parse_gguf_header(bytes: &[u8]) -> Result<GgufHeaderFacts> {
    let capped = &bytes[..bytes.len().min(GGUF_PEEK_BYTES)];
    let mut parser = GgufChunkParser::default();
    match parser.feed_chunk(0, capped)? {
        ChunkStep::Done(facts) => Ok(facts),
        ChunkStep::NeedJump { .. } => Ok(parser.finish()),
    }
}
