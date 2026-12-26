//! Stateful GGUF chunk parser supporting bounded remote HTTP `Range` jumps past large arrays.

use std::collections::{BTreeSet, HashMap};

use anyhow::{Context, Result, bail};

use super::gguf_probe::{
    GGUF_JUMP_BYTES, GGUF_MAGIC, GGUF_PEEK_BYTES, GgufHeaderFacts, MAX_KV_ENTRIES,
    MAX_STRING_BYTES, MAX_TENSOR_INSPECT, MetaVal, finalize_facts, is_wanted_key,
    record_tensor_prefix, scalar_width,
};

/// Outcome of feeding one HTTP `Range` chunk into [`GgufChunkParser`].
#[derive(Debug)]
pub enum ChunkStep {
    Done(GgufHeaderFacts),
    NeedJump { offset: u64, window_bytes: usize },
}

#[derive(Debug, Clone, Copy)]
struct PendingArray {
    elem_type: u32,
    remaining: u64,
}

/// Stateful parser for remote GGUF `Range` chunks that jumps past huge arrays cleanly.
#[derive(Debug, Default)]
pub struct GgufChunkParser {
    header_done: bool,
    version: u32,
    tensor_count: u64,
    kv_count: u64,
    kv_done: u64,
    kv: HashMap<String, MetaVal>,
    pending_array: Option<PendingArray>,
    tensors_done: u64,
    prefixes: BTreeSet<String>,
}

impl GgufChunkParser {
    /// Finalize whatever facts have been collected so far.
    pub fn finish(&self) -> GgufHeaderFacts {
        finalize_facts(
            self.version,
            &self.kv,
            self.prefixes.iter().cloned().collect(),
        )
    }

    /// Feed a slice located at file byte `chunk_start` and advance parsing.
    pub fn feed_chunk(&mut self, chunk_start: u64, bytes: &[u8]) -> Result<ChunkStep> {
        let mut pos: usize = 0;
        if !self.header_done {
            if bytes.len() < 24 {
                bail!("GGUF header too short");
            }
            if &bytes[..4] != GGUF_MAGIC {
                bail!("Invalid GGUF magic bytes");
            }
            let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            if version != 2 && version != 3 {
                bail!("Unsupported GGUF version {version} (expected 2 or 3)");
            }
            self.version = version;
            self.tensor_count = u64::from_le_bytes(
                bytes[8..16]
                    .try_into()
                    .context("GGUF tensor_count slice error")?,
            );
            self.kv_count = u64::from_le_bytes(
                bytes[16..24]
                    .try_into()
                    .context("GGUF kv_count slice error")?,
            );
            self.header_done = true;
            pos = 24;
        }

        if let Some(step) = self.advance_pending_array(chunk_start, bytes, &mut pos)? {
            return Ok(step);
        }
        if let Some(step) = self.advance_kv_entries(chunk_start, bytes, &mut pos)? {
            return Ok(step);
        }
        if let Some(step) = self.advance_tensors(chunk_start, bytes, &mut pos) {
            return Ok(step);
        }
        Ok(ChunkStep::Done(self.finish()))
    }

    fn advance_kv_entries(
        &mut self,
        chunk_start: u64,
        bytes: &[u8],
        pos: &mut usize,
    ) -> Result<Option<ChunkStep>> {
        let kv_limit = self.kv_count.min(MAX_KV_ENTRIES);
        while self.kv_done < kv_limit {
            let entry_start = *pos;
            let Some((key, vtype)) = read_key_and_type(bytes, pos)? else {
                return Ok(Some(jump_at(chunk_start, entry_start, GGUF_PEEK_BYTES)));
            };
            if let Some(w) = scalar_width(vtype) {
                let w_usize = usize::try_from(w).unwrap_or(8);
                if pos.saturating_add(w_usize) > bytes.len() {
                    return Ok(Some(jump_at(chunk_start, entry_start, GGUF_PEEK_BYTES)));
                }
                if is_wanted_key(&key) {
                    if vtype == 4 {
                        let v = u32::from_le_bytes(
                            bytes[*pos..*pos + 4]
                                .try_into()
                                .context("GGUF u32 slice error")?,
                        );
                        self.kv.insert(key, MetaVal::U32(v));
                    } else if vtype == 10 {
                        let v = u64::from_le_bytes(
                            bytes[*pos..*pos + 8]
                                .try_into()
                                .context("GGUF u64 slice error")?,
                        );
                        self.kv.insert(key, MetaVal::U64(v));
                    }
                }
                *pos += w_usize;
                self.kv_done += 1;
            } else if vtype == 8 {
                let Some(len) = slice_u64(bytes, pos) else {
                    return Ok(Some(jump_at(chunk_start, entry_start, GGUF_PEEK_BYTES)));
                };
                let len_usize = usize::try_from(len).unwrap_or(usize::MAX);
                if pos.saturating_add(len_usize) > bytes.len() {
                    if is_wanted_key(&key) {
                        return Ok(Some(jump_at(chunk_start, entry_start, GGUF_PEEK_BYTES)));
                    }
                    self.kv_done += 1;
                    let target = chunk_start
                        .saturating_add(u64::try_from(*pos).unwrap_or(0))
                        .saturating_add(len);
                    return Ok(Some(ChunkStep::NeedJump {
                        offset: target,
                        window_bytes: GGUF_PEEK_BYTES,
                    }));
                }
                if is_wanted_key(&key) && len_usize <= MAX_STRING_BYTES {
                    let s = String::from_utf8_lossy(&bytes[*pos..*pos + len_usize]).into_owned();
                    self.kv.insert(key, MetaVal::Str(s));
                }
                *pos += len_usize;
                self.kv_done += 1;
            } else if vtype == 9 {
                let (Some(elem_type), Some(count)) = (slice_u32(bytes, pos), slice_u64(bytes, pos))
                else {
                    return Ok(Some(jump_at(chunk_start, entry_start, GGUF_PEEK_BYTES)));
                };
                self.pending_array = Some(PendingArray {
                    elem_type,
                    remaining: count,
                });
                if let Some(step) = self.advance_pending_array(chunk_start, bytes, pos)? {
                    return Ok(Some(step));
                }
            } else {
                bail!("Unsupported GGUF metadata type {vtype}");
            }
        }
        Ok(None)
    }

    fn advance_tensors(
        &mut self,
        chunk_start: u64,
        bytes: &[u8],
        pos: &mut usize,
    ) -> Option<ChunkStep> {
        if self.kv_count > MAX_KV_ENTRIES {
            return None;
        }
        let limit = self.tensor_count.min(MAX_TENSOR_INSPECT);
        while self.tensors_done < limit {
            let t_start = *pos;
            let Some(name_len) = slice_u64(bytes, pos) else {
                if self.tensors_done == 0 {
                    return Some(jump_at(chunk_start, t_start, GGUF_PEEK_BYTES));
                }
                break;
            };
            let name_usize = usize::try_from(name_len).unwrap_or(usize::MAX);
            if name_usize > MAX_STRING_BYTES || pos.saturating_add(name_usize) > bytes.len() {
                if self.tensors_done == 0 {
                    return Some(jump_at(chunk_start, t_start, GGUF_PEEK_BYTES));
                }
                break;
            }
            let name = String::from_utf8_lossy(&bytes[*pos..*pos + name_usize]).into_owned();
            *pos += name_usize;
            let Some(n_dims) = slice_u32(bytes, pos) else {
                break;
            };
            let skip_n = usize::try_from(n_dims)
                .ok()
                .and_then(|d| d.checked_mul(8))
                .and_then(|b| b.checked_add(12))
                .unwrap_or(usize::MAX);
            if pos.saturating_add(skip_n) > bytes.len() {
                break;
            }
            *pos += skip_n;
            record_tensor_prefix(&mut self.prefixes, name);
            self.tensors_done += 1;
        }
        None
    }

    fn advance_pending_array(
        &mut self,
        chunk_start: u64,
        bytes: &[u8],
        pos: &mut usize,
    ) -> Result<Option<ChunkStep>> {
        let Some(mut pa) = self.pending_array.take() else {
            return Ok(None);
        };
        if let Some(w) = scalar_width(pa.elem_type) {
            let total = pa
                .remaining
                .checked_mul(w)
                .context("GGUF array byte overflow")?;
            let total_usize = usize::try_from(total).unwrap_or(usize::MAX);
            if pos.saturating_add(total_usize) <= bytes.len() {
                *pos += total_usize;
                self.kv_done += 1;
                return Ok(None);
            }
            self.kv_done += 1;
            let offset = chunk_start
                .saturating_add(u64::try_from(*pos).unwrap_or(0))
                .saturating_add(total);
            return Ok(Some(ChunkStep::NeedJump {
                offset,
                window_bytes: GGUF_PEEK_BYTES,
            }));
        }
        if pa.elem_type == 8 {
            while pa.remaining > 0 {
                let elem_start = *pos;
                let Some(len) = slice_u64(bytes, pos) else {
                    self.pending_array = Some(pa);
                    return Ok(Some(jump_at(chunk_start, elem_start, GGUF_JUMP_BYTES)));
                };
                let len_usize = usize::try_from(len).unwrap_or(usize::MAX);
                if pos.saturating_add(len_usize) > bytes.len() {
                    if len > u64::try_from(GGUF_JUMP_BYTES).unwrap_or(u64::MAX) {
                        pa.remaining -= 1;
                        self.pending_array = (pa.remaining > 0).then_some(pa);
                        if self.pending_array.is_none() {
                            self.kv_done += 1;
                        }
                        let offset = chunk_start
                            .saturating_add(u64::try_from(*pos).unwrap_or(0))
                            .saturating_add(len);
                        return Ok(Some(ChunkStep::NeedJump {
                            offset,
                            window_bytes: GGUF_JUMP_BYTES,
                        }));
                    }
                    self.pending_array = Some(pa);
                    return Ok(Some(jump_at(chunk_start, elem_start, GGUF_JUMP_BYTES)));
                }
                *pos += len_usize;
                pa.remaining -= 1;
            }
            self.kv_done += 1;
            return Ok(None);
        }
        bail!(
            "Unsupported nested GGUF array element type {}",
            pa.elem_type
        );
    }
}

fn slice_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    if end > bytes.len() {
        return None;
    }
    let val = u32::from_le_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos = end;
    Some(val)
}

fn slice_u64(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let end = pos.checked_add(8)?;
    if end > bytes.len() {
        return None;
    }
    let arr: [u8; 8] = bytes[*pos..end].try_into().ok()?;
    *pos = end;
    Some(u64::from_le_bytes(arr))
}

fn read_key_and_type(bytes: &[u8], pos: &mut usize) -> Result<Option<(String, u32)>> {
    let Some(key_len) = slice_u64(bytes, pos) else {
        return Ok(None);
    };
    let key_usize = usize::try_from(key_len)
        .ok()
        .filter(|&n| n <= MAX_STRING_BYTES)
        .context("GGUF key length exceeds safety bound")?;
    if pos.saturating_add(key_usize) > bytes.len() {
        return Ok(None);
    }
    let key = String::from_utf8_lossy(&bytes[*pos..*pos + key_usize]).into_owned();
    *pos += key_usize;
    let Some(vtype) = slice_u32(bytes, pos) else {
        return Ok(None);
    };
    Ok(Some((key, vtype)))
}

fn jump_at(chunk_start: u64, rel_pos: usize, window_bytes: usize) -> ChunkStep {
    ChunkStep::NeedJump {
        offset: chunk_start.saturating_add(u64::try_from(rel_pos).unwrap_or(0)),
        window_bytes,
    }
}
