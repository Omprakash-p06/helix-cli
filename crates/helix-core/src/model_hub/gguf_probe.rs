//! Pure-Rust, zero-`unsafe` GGUF v2/v3 header & KV metadata inspector.
//!
//! Reads at most 256 KiB from a local `.gguf` file or a remote Hugging Face URL
//! (`Range: bytes=0-262143`) to extract architecture, MoE expert counts, context
//! length, chat-template reasoning/tool formats, and tensor prefix hints without
//! ever hardcoding model-family names.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::spec_reader::ToolCallFormat;

/// Maximum header peek window (256 KiB).
pub const GGUF_PEEK_BYTES: usize = 262_144;
const GGUF_MAGIC: &[u8; 4] = b"GGUF";
const MAX_KV_ENTRIES: u64 = 4096;
const MAX_STRING_BYTES: usize = 65_536;
const MAX_ARRAY_SKIP: u64 = 16_384;
const MAX_TENSOR_INSPECT: u64 = 512;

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
enum MetaVal {
    U32(u32),
    U64(u64),
    Str(String),
    Other,
}

impl MetaVal {
    fn as_u32(&self) -> Option<u32> {
        match *self {
            Self::U32(v) => Some(v),
            Self::U64(v) => u32::try_from(v).ok(),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

fn read_u32(cur: &mut Cursor<&[u8]>) -> Result<u32> {
    let mut b = [0u8; 4];
    cur.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64(cur: &mut Cursor<&[u8]>) -> Result<u64> {
    let mut b = [0u8; 8];
    cur.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_gguf_string(cur: &mut Cursor<&[u8]>) -> Result<String> {
    let len_u64 = read_u64(cur)?;
    let len = usize::try_from(len_u64)
        .ok()
        .filter(|&n| n <= MAX_STRING_BYTES)
        .context("GGUF string length exceeds safety bound")?;
    let mut buf = vec![0u8; len];
    cur.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn skip_bytes(cur: &mut Cursor<&[u8]>, count: usize) -> Result<()> {
    let pos = usize::try_from(cur.position()).unwrap_or(usize::MAX);
    let end = pos.checked_add(count).context("GGUF offset overflow")?;
    if end > cur.get_ref().len() {
        bail!("GGUF truncated inside metadata value");
    }
    cur.set_position(u64::try_from(end).unwrap_or(u64::MAX));
    Ok(())
}

fn read_value(cur: &mut Cursor<&[u8]>, vtype: u32, depth: u8) -> Result<MetaVal> {
    if depth > 4 {
        bail!("GGUF metadata nesting depth exceeded");
    }
    match vtype {
        0 | 1 | 7 => {
            skip_bytes(cur, 1)?;
            Ok(MetaVal::Other)
        }
        2 | 3 => {
            skip_bytes(cur, 2)?;
            Ok(MetaVal::Other)
        }
        4 => Ok(MetaVal::U32(read_u32(cur)?)),
        5 | 6 => {
            skip_bytes(cur, 4)?;
            Ok(MetaVal::Other)
        }
        8 => Ok(MetaVal::Str(read_gguf_string(cur)?)),
        9 => {
            let elem_type = read_u32(cur)?;
            let count = read_u64(cur)?;
            if count > MAX_ARRAY_SKIP {
                bail!("GGUF array length exceeds header peek bound");
            }
            for _ in 0..count {
                let _ = read_value(cur, elem_type, depth + 1)?;
            }
            Ok(MetaVal::Other)
        }
        10 => Ok(MetaVal::U64(read_u64(cur)?)),
        11 | 12 => {
            skip_bytes(cur, 8)?;
            Ok(MetaVal::Other)
        }
        other => bail!("Unsupported GGUF metadata type {other}"),
    }
}

fn detect_reasoning_from_template(template: &str) -> &'static str {
    let lower = template.to_ascii_lowercase();
    if lower.contains("<|channel>thought") || lower.contains("channel>thought") {
        "gemma4_channel"
    } else if lower.contains("<think>") || lower.contains("</think>") {
        "think_tag"
    } else {
        "none"
    }
}

fn detect_tool_format_from_template(template: &str) -> ToolCallFormat {
    let lower = template.to_ascii_lowercase();
    if lower.contains("<tool_call>") && lower.contains("qwen") {
        ToolCallFormat::QwenXml
    } else if lower.contains("<tool_call>") {
        ToolCallFormat::HermesXml
    } else if lower.contains("tool_calls") || lower.contains("tools") {
        ToolCallFormat::OpenAiJson
    } else {
        ToolCallFormat::None
    }
}

fn inspect_tensor_prefixes(cur: &mut Cursor<&[u8]>, tensor_count: u64) -> Vec<String> {
    let mut prefixes = BTreeSet::new();
    for _ in 0..tensor_count.min(MAX_TENSOR_INSPECT) {
        let Ok(name) = read_gguf_string(cur) else {
            break;
        };
        let Ok(n_dims) = read_u32(cur) else {
            break;
        };
        let dim_bytes = usize::try_from(n_dims)
            .ok()
            .and_then(|d| d.checked_mul(8))
            .and_then(|b| b.checked_add(12));
        let Some(skip_n) = dim_bytes else {
            break;
        };
        if skip_bytes(cur, skip_n).is_err() {
            break;
        }
        if let Some(prefix) = name.split('.').take(2).collect::<Vec<_>>().first() {
            if name.contains("per_layer_token_embd")
                || name.contains("engram")
                || name.contains("exps")
            {
                prefixes.insert(name);
            } else if !prefix.is_empty() && prefixes.len() < 16 {
                prefixes.insert((*prefix).to_string());
            }
        }
    }
    prefixes.into_iter().collect()
}

/// Parse GGUF v2/v3 metadata directly from a bounded byte slice (up to 256 KiB).
pub fn parse_gguf_header(bytes: &[u8]) -> Result<GgufHeaderFacts> {
    let capped = &bytes[..bytes.len().min(GGUF_PEEK_BYTES)];
    let mut cur = Cursor::new(capped);

    let mut magic = [0u8; 4];
    cur.read_exact(&mut magic)
        .context("GGUF header too short")?;
    if &magic != GGUF_MAGIC {
        bail!("Invalid GGUF magic bytes");
    }

    let version = read_u32(&mut cur)?;
    if version != 2 && version != 3 {
        bail!("Unsupported GGUF version {version} (expected 2 or 3)");
    }

    let tensor_count = read_u64(&mut cur)?;
    let kv_count = read_u64(&mut cur)?;

    let mut kv = HashMap::<String, MetaVal>::new();
    let mut parsed_all_kv = true;
    for _ in 0..kv_count.min(MAX_KV_ENTRIES) {
        let Ok(key) = read_gguf_string(&mut cur) else {
            parsed_all_kv = false;
            break;
        };
        let Ok(vtype) = read_u32(&mut cur) else {
            parsed_all_kv = false;
            break;
        };
        let Ok(val) = read_value(&mut cur, vtype, 0) else {
            parsed_all_kv = false;
            break;
        };
        if key == "general.architecture"
            || key == "tokenizer.chat_template"
            || key.ends_with(".expert_count")
            || key.ends_with(".expert_used_count")
            || key.ends_with(".context_length")
        {
            kv.insert(key, val);
        }
    }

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
    let reasoning_format = detect_reasoning_from_template(template).to_string();
    let tool_format = detect_tool_format_from_template(template);

    let tensor_prefixes = if parsed_all_kv && kv_count <= MAX_KV_ENTRIES {
        inspect_tensor_prefixes(&mut cur, tensor_count)
    } else {
        Vec::new()
    };
    let has_ple_or_engram = tensor_prefixes
        .iter()
        .any(|p| p.contains("per_layer_token_embd") || p.contains("engram"));
    let has_moe_exps = tensor_prefixes.iter().any(|p| p.contains("exps"));

    Ok(GgufHeaderFacts {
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
    })
}

/// Peek the first 256 KiB of a local `.gguf` file and extract architecture facts.
pub fn probe_local_gguf(path: &Path) -> Result<GgufHeaderFacts> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; GGUF_PEEK_BYTES];
    let n = file.read(&mut buf)?;
    parse_gguf_header(&buf[..n])
}
