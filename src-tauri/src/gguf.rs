//! Minimal GGUF metadata reader, matching Electron's `gguf.ts`.
//!
//! Only the header and key/value block are parsed. Tensor data is never read.
//! Split models (`name-00001-of-00003.gguf`) report the combined size of every
//! shard, because llama.cpp is handed the first shard and loads the rest.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const GGUF_MAGIC: u32 = 0x4655_4747;
const INITIAL_READ: usize = 1 << 20;
const MAX_READ: usize = 32 << 20;

const FILE_TYPES: &[(u32, &str)] = &[
    (0, "F32"),
    (1, "F16"),
    (2, "Q4_0"),
    (3, "Q4_1"),
    (7, "Q8_0"),
    (8, "Q5_0"),
    (9, "Q5_1"),
    (10, "Q2_K"),
    (11, "Q3_K_S"),
    (12, "Q3_K_M"),
    (13, "Q3_K_L"),
    (14, "Q4_K_S"),
    (15, "Q4_K_M"),
    (16, "Q5_K_S"),
    (17, "Q5_K_M"),
    (18, "Q6_K"),
    (19, "IQ2_XXS"),
    (20, "IQ2_XS"),
    (21, "Q2_K_S"),
    (22, "IQ3_XS"),
    (23, "IQ3_XXS"),
    (24, "IQ1_S"),
    (25, "IQ4_NL"),
    (26, "IQ3_S"),
    (27, "IQ3_M"),
    (28, "IQ2_S"),
    (29, "IQ2_M"),
    (30, "IQ4_XS"),
    (31, "IQ1_M"),
    (32, "BF16"),
    (36, "TQ1_0"),
    (37, "TQ2_0"),
];

#[derive(Debug, Clone)]
pub enum GgufValue {
    Number(f64),
    String(String),
    Null,
}

impl GgufValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|n| n as i64)
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TensorInfo {
    pub name: String,
    pub offset: u64,
}

#[derive(Debug, Clone)]
pub struct GgufHeader {
    pub kv: HashMap<String, GgufValue>,
    pub array_lengths: HashMap<String, u64>,
    pub tensors: Option<Vec<TensorInfo>>,
    pub data_start: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct ParseOptions {
    pub allow_truncated: bool,
    pub tensors: bool,
}

#[derive(Debug, Clone)]
pub struct SsmShape {
    pub state_size: i64,
    pub inner_size: i64,
    pub group_count: i64,
    pub time_step_rank: i64,
    pub conv_kernel: i64,
}

#[derive(Debug, Clone, Default)]
pub struct GgufMetadata {
    pub path: String,
    pub file_name: String,
    pub file_size: u64,
    pub architecture: String,
    pub name: String,
    pub block_count: Option<i64>,
    pub context_length: Option<i64>,
    pub embedding_length: Option<i64>,
    pub head_count: Option<i64>,
    pub head_count_kv: Option<i64>,
    pub quant: Option<String>,
    pub parameter_count: Option<f64>,
    pub has_chat_template: bool,
    pub vocab_size: Option<i64>,
    pub is_projector: bool,
    pub feed_forward_length: Option<i64>,
    pub key_length: Option<i64>,
    pub value_length: Option<i64>,
    pub full_attention_interval: Option<i64>,
    pub nextn_layers: Option<i64>,
    pub ssm: Option<SsmShape>,
    pub tokenizer_model: Option<String>,
    pub tokenizer_pre: Option<String>,
    pub expert_count: Option<i64>,
    pub expert_used_count: Option<i64>,
    pub expert_feed_forward_length: Option<i64>,
    pub expert_bytes_per_block: Option<Vec<u64>>,
    pub embedding_bytes: Option<u64>,
    pub unused_bytes: Option<u64>,
}

struct Cursor<'a> {
    buf: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, offset: 0 }
    }
    fn need(&self, n: usize) -> Result<(), String> {
        if self.offset + n > self.buf.len() {
            Err("gguf: header truncated".into())
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        let v = self.buf[self.offset];
        self.offset += 1;
        Ok(v)
    }
    fn i8(&mut self) -> Result<i8, String> {
        Ok(self.u8()? as i8)
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_le_bytes(self.buf[self.offset..self.offset + 2].try_into().unwrap());
        self.offset += 2;
        Ok(v)
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(self.u16()? as i16)
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let v = u32::from_le_bytes(self.buf[self.offset..self.offset + 4].try_into().unwrap());
        self.offset += 4;
        Ok(v)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn f32(&mut self) -> Result<f32, String> {
        self.need(4)?;
        let v = f32::from_le_bytes(self.buf[self.offset..self.offset + 4].try_into().unwrap());
        self.offset += 4;
        Ok(v)
    }
    fn f64(&mut self) -> Result<f64, String> {
        self.need(8)?;
        let v = f64::from_le_bytes(self.buf[self.offset..self.offset + 8].try_into().unwrap());
        self.offset += 8;
        Ok(v)
    }
    fn u64(&mut self) -> Result<u64, String> {
        self.need(8)?;
        let v = u64::from_le_bytes(self.buf[self.offset..self.offset + 8].try_into().unwrap());
        self.offset += 8;
        Ok(v)
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(self.u64()? as i64)
    }
    fn str(&mut self) -> Result<String, String> {
        let len = self.u64()? as usize;
        self.need(len)?;
        let s = String::from_utf8_lossy(&self.buf[self.offset..self.offset + len]).into_owned();
        self.offset += len;
        Ok(s)
    }
}

fn truncated(err: &str) -> bool {
    err.contains("truncated")
}

fn read_value(c: &mut Cursor, ty: u32) -> Result<GgufValue, String> {
    Ok(match ty {
        0 => GgufValue::Number(c.u8()? as f64),
        1 => GgufValue::Number(c.i8()? as f64),
        2 => GgufValue::Number(c.u16()? as f64),
        3 => GgufValue::Number(c.i16()? as f64),
        4 => GgufValue::Number(c.u32()? as f64),
        5 => GgufValue::Number(c.i32()? as f64),
        6 => GgufValue::Number(c.f32()? as f64),
        7 => {
            // Booleans are not used by anything that reads a header.
            c.u8()?;
            GgufValue::Null
        }
        8 => GgufValue::String(c.str()?),
        10 => GgufValue::Number(c.u64()? as f64),
        11 => GgufValue::Number(c.i64()? as f64),
        12 => GgufValue::Number(c.f64()?),
        _ => return Err(format!("gguf: unsupported value type {ty}")),
    })
}

fn fixed_width(ty: u32) -> Option<usize> {
    Some(match ty {
        0 | 1 | 7 => 1,
        2 | 3 => 2,
        4 | 5 | 6 => 4,
        10 | 11 | 12 => 8,
        _ => return None,
    })
}

fn skip_array(c: &mut Cursor, on_count: &mut dyn FnMut(u64)) -> Result<u64, String> {
    let elem = c.u32()?;
    let count = c.u64()?;
    on_count(count);
    if elem == 8 {
        for _ in 0..count {
            c.str()?;
        }
        return Ok(count);
    }
    let width = fixed_width(elem).ok_or_else(|| format!("gguf: unsupported array type {elem}"))?;
    let bytes = width.saturating_mul(count as usize);
    c.need(bytes)?;
    c.offset += bytes;
    Ok(count)
}

pub fn parse_gguf_header(buf: &[u8], options: ParseOptions) -> Result<GgufHeader, String> {
    let mut c = Cursor::new(buf);
    if c.u32()? != GGUF_MAGIC {
        return Err("gguf: bad magic (not a GGUF file)".into());
    }
    let version = c.u32()?;
    if version < 2 || version > 3 {
        return Err(format!("gguf: unsupported version {version}"));
    }
    let tensor_count = c.u64()?;
    let kv_count = c.u64()?;
    let mut kv = HashMap::new();
    let mut array_lengths = HashMap::new();
    let mut truncated_flag = false;
    for _ in 0..kv_count {
        match (|| {
            let key = c.str()?;
            let ty = c.u32()?;
            if ty == 9 {
                skip_array(&mut c, &mut |count| {
                    array_lengths.insert(key.clone(), count);
                })?;
                kv.insert(key, GgufValue::Null);
            } else {
                kv.insert(key, read_value(&mut c, ty)?);
            }
            Ok::<(), String>(())
        })() {
            Ok(()) => {}
            Err(err) if options.allow_truncated && truncated(&err) => {
                truncated_flag = true;
                break;
            }
            Err(err) => return Err(err),
        }
    }
    if !options.tensors || truncated_flag {
        return Ok(GgufHeader {
            kv,
            array_lengths,
            tensors: None,
            data_start: None,
        });
    }
    let mut tensors = Vec::new();
    for _ in 0..tensor_count {
        let name = c.str()?;
        let dims = c.u32()?;
        for _ in 0..dims {
            c.u64()?;
        }
        c.u32()?;
        tensors.push(TensorInfo {
            name,
            offset: c.u64()?,
        });
    }
    let alignment = kv
        .get("general.alignment")
        .and_then(GgufValue::as_f64)
        .unwrap_or(32.0) as u64;
    let alignment = if alignment == 0 { 32 } else { alignment };
    let data_start = ((c.offset as u64 + alignment - 1) / alignment) * alignment;
    Ok(GgufHeader {
        kv,
        array_lengths,
        tensors: Some(tensors),
        data_start: Some(data_start),
    })
}

fn tensor_sizes(header: &GgufHeader, file_size: u64) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();
    let (Some(tensors), Some(data_start)) = (&header.tensors, header.data_start) else {
        return sizes;
    };
    if tensors.is_empty() {
        return sizes;
    }
    let mut sorted = tensors.clone();
    sorted.sort_by_key(|t| t.offset);
    for (i, tensor) in sorted.iter().enumerate() {
        let end = if i + 1 < sorted.len() {
            sorted[i + 1].offset
        } else {
            file_size.saturating_sub(data_start)
        };
        sizes.insert(tensor.name.clone(), end.saturating_sub(tensor.offset));
    }
    sizes
}

pub fn unused_block_bytes(header: &GgufHeader, file_size: u64, first_unused: Option<i64>) -> Option<u64> {
    let first = first_unused?;
    let sizes = tensor_sizes(header, file_size);
    if sizes.is_empty() {
        return None;
    }
    let mut bytes = 0u64;
    for (name, size) in sizes {
        if let Some(block) = block_index(&name) {
            if block >= first {
                bytes += size;
            }
        }
    }
    Some(bytes)
}

pub fn embedding_bytes(header: &GgufHeader, file_size: u64) -> Option<u64> {
    let sizes = tensor_sizes(header, file_size);
    if sizes.is_empty() {
        return None;
    }
    let token = if sizes.contains_key("output.weight") {
        *sizes.get("token_embd.weight").unwrap_or(&0)
    } else {
        0
    };
    Some(token + sizes.get("per_layer_token_embd.weight").copied().unwrap_or(0))
}

pub fn expert_bytes_per_block(header: &GgufHeader, file_size: u64, blocks: Option<i64>) -> Option<Vec<u64>> {
    let blocks = blocks.filter(|n| *n > 0)? as usize;
    let mut bytes = vec![0u64; blocks];
    let mut found = false;
    for (name, size) in tensor_sizes(header, file_size) {
        if let Some(block) = expert_block(&name) {
            if (block as usize) < blocks {
                bytes[block as usize] += size;
                found = true;
            }
        }
    }
    found.then_some(bytes)
}

fn block_index(name: &str) -> Option<i64> {
    let rest = name.strip_prefix("blk.")?;
    let num = rest.split('.').next()?;
    num.parse().ok()
}

fn expert_block(name: &str) -> Option<i64> {
    // blk.N.ffn_*_exps
    let rest = name.strip_prefix("blk.")?;
    let (num, tail) = rest.split_once('.')?;
    if tail.starts_with("ffn_") && tail.contains("_exps") {
        num.parse().ok()
    } else {
        None
    }
}

pub fn parse_size_label(label: &str) -> Option<f64> {
    let trimmed = label.trim();
    let (num, scale) = match trimmed.chars().last() {
        Some(c) if c.is_ascii_alphabetic() => {
            let scale = match c.to_ascii_uppercase() {
                'K' => 1e3,
                'M' => 1e6,
                'B' => 1e9,
                'T' => 1e12,
                _ => return None,
            };
            (&trimmed[..trimmed.len() - 1], scale)
        }
        _ => (trimmed, 1.0),
    };
    num.trim().parse::<f64>().ok().map(|n| n * scale)
}

pub fn is_projector_header(architecture: &str, general_type: Option<&GgufValue>, file_name: &str) -> bool {
    if architecture == "clip" {
        return true;
    }
    if let Some(GgufValue::String(ty)) = general_type {
        if ty.starts_with("clip") {
            return true;
        }
    }
    let lower = file_name.to_ascii_lowercase();
    lower.starts_with("mmproj-") || lower.starts_with("mmproj_") || lower.starts_with("mmproj.")
}

fn num(kv: &HashMap<String, GgufValue>, key: &str) -> Option<i64> {
    kv.get(key).and_then(GgufValue::as_i64)
}

fn num_f(kv: &HashMap<String, GgufValue>, key: &str) -> Option<f64> {
    kv.get(key).and_then(GgufValue::as_f64)
}

pub fn read_gguf_metadata(path: &Path) -> Result<GgufMetadata, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut read_size = INITIAL_READ.min(size as usize).max(1);
    let mut header = None;
    let mut last_err = None;
    while read_size <= MAX_READ {
        let mut buf = vec![0u8; read_size.min(size as usize)];
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        file.read_exact(&mut buf).map_err(|e| e.to_string())?;
        match parse_gguf_header(&buf, ParseOptions { tensors: true, allow_truncated: false }) {
            Ok(parsed) => {
                header = Some(parsed);
                break;
            }
            Err(err) => {
                let retry = truncated(&err) && (read_size as u64) < size;
                last_err = Some(err);
                if !retry {
                    return Err(last_err.unwrap());
                }
                read_size = (read_size * 4).min(MAX_READ);
            }
        }
    }
    let header = header.ok_or_else(|| last_err.unwrap_or_else(|| "gguf: could not read header".into()))?;
    metadata_from_header(path, size, &header)
}

/// Prefer meaningful GGUF metadata. Some conversions use a cache directory's
/// name (such as "Hf") for general.name, rather than the actual model name.
/// Fall back to the file's stem, never a containing directory.
pub(crate) fn model_display_name(name: Option<&str>, file_name: &str) -> String {
    if let Some(name) = name.map(str::trim).filter(|name| {
        !name.is_empty()
            && !matches!(
                name.to_ascii_lowercase().as_str(),
                "hf" | "huggingface" | "model" | "models" | "gguf" | "unknown"
            )
    }) {
        return name.to_string();
    }
    Path::new(file_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(file_name)
        .to_string()
}

fn metadata_from_header(path: &Path, size: u64, header: &GgufHeader) -> Result<GgufMetadata, String> {
    let kv = &header.kv;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let arch = kv
        .get("general.architecture")
        .and_then(GgufValue::as_str)
        .unwrap_or("unknown")
        .to_string();
    let file_type = num(kv, "general.file_type");
    let name_val = kv.get("general.name").and_then(GgufValue::as_str);
    let size_label = kv.get("general.size_label").and_then(GgufValue::as_str);
    let block_count = num(kv, &format!("{arch}.block_count"));
    let nextn = num(kv, &format!("{arch}.nextn_predict_layers"));
    let ssm = match (num(kv, &format!("{arch}.ssm.state_size")), num(kv, &format!("{arch}.ssm.inner_size"))) {
        (Some(state_size), Some(inner_size)) => Some(SsmShape {
            state_size,
            inner_size,
            group_count: num(kv, &format!("{arch}.ssm.group_count")).unwrap_or(1),
            time_step_rank: num(kv, &format!("{arch}.ssm.time_step_rank")).unwrap_or(1),
            conv_kernel: num(kv, &format!("{arch}.ssm.conv_kernel")).unwrap_or(4),
        }),
        _ => None,
    };
    let file_size = split_shard_total(path).unwrap_or(size);
    Ok(GgufMetadata {
        path: path.to_string_lossy().into_owned(),
        file_name: file_name.clone(),
        file_size,
        architecture: arch.clone(),
        name: model_display_name(name_val, &file_name),
        block_count,
        context_length: num(kv, &format!("{arch}.context_length")),
        embedding_length: num(kv, &format!("{arch}.embedding_length")),
        head_count: num(kv, &format!("{arch}.attention.head_count")),
        head_count_kv: num(kv, &format!("{arch}.attention.head_count_kv")),
        quant: file_type.map(|ty| {
            FILE_TYPES
                .iter()
                .find(|(id, _)| *id == ty as u32)
                .map(|(_, name)| (*name).to_string())
                .unwrap_or_else(|| format!("type {ty}"))
        }),
        parameter_count: num_f(kv, "general.parameter_count").or_else(|| size_label.and_then(parse_size_label)),
        has_chat_template: kv.contains_key("tokenizer.chat_template"),
        vocab_size: header.array_lengths.get("tokenizer.ggml.tokens").map(|n| *n as i64),
        is_projector: is_projector_header(&arch, kv.get("general.type"), &file_name),
        feed_forward_length: num(kv, &format!("{arch}.feed_forward_length")),
        key_length: num(kv, &format!("{arch}.attention.key_length")),
        value_length: num(kv, &format!("{arch}.attention.value_length")),
        full_attention_interval: num(kv, &format!("{arch}.full_attention_interval")),
        nextn_layers: nextn,
        ssm,
        tokenizer_model: kv.get("tokenizer.ggml.model").and_then(GgufValue::as_str).map(str::to_string),
        tokenizer_pre: kv.get("tokenizer.ggml.pre").and_then(GgufValue::as_str).map(str::to_string),
        expert_count: num(kv, &format!("{arch}.expert_count")),
        expert_used_count: num(kv, &format!("{arch}.expert_used_count")),
        expert_feed_forward_length: num(kv, &format!("{arch}.expert_feed_forward_length")),
        expert_bytes_per_block: expert_bytes_per_block(header, size, block_count),
        embedding_bytes: embedding_bytes(header, size),
        unused_bytes: match (block_count, nextn) {
            (Some(blocks), Some(n)) if n > 0 => unused_block_bytes(header, size, Some(blocks - n)),
            _ => None,
        },
    })
}

/// Combined size of `*-00001-of-N.gguf` and its sibling shards.
pub fn split_shard_total(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let (stem, total) = split_shard_parts(name)?;
    if !name.contains("-00001-of-") {
        return None;
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut sum = 0u64;
    for i in 1..=total {
        let shard = dir.join(format!("{stem}-{i:05}-of-{total:05}.gguf"));
        sum = sum.saturating_add(std::fs::metadata(&shard).ok()?.len());
    }
    Some(sum)
}

/// The parts after `*-00001-of-N.gguf` that are beside it.
pub fn later_shards(first: &Path) -> Vec<PathBuf> {
    let Some(name) = first.file_name().and_then(|n| n.to_str()) else { return Vec::new() };
    let Some((_, total)) = split_shard_parts(name).filter(|_| !is_later_shard(name)) else { return Vec::new() };
    let numbered = |i: u32| name.replacen("-00001-of-", &format!("-{i:05}-of-"), 1);
    (2..=total).map(|i| first.with_file_name(numbered(i))).filter(|path| path.is_file()).collect()
}

pub fn split_shard_parts(file_name: &str) -> Option<(String, u32)> {
    let lower = file_name.to_ascii_lowercase();
    let body = lower.strip_suffix(".gguf")?;
    let of = body.rfind("-of-")?;
    let total: u32 = body[of + 4..].parse().ok()?;
    let before = &body[..of];
    let dash = before.rfind('-')?;
    let index: u32 = before[dash + 1..].parse().ok()?;
    if index == 0 || total == 0 || before[dash + 1..].len() != 5 {
        return None;
    }
    let stem = file_name[..dash].to_string();
    Some((stem, total))
}

pub fn is_later_shard(file_name: &str) -> bool {
    split_shard_parts(file_name)
        .and_then(|_| {
            let lower = file_name.to_ascii_lowercase();
            let body = lower.strip_suffix(".gguf")?;
            let of = body.rfind("-of-")?;
            let before = &body[..of];
            let dash = before.rfind('-')?;
            before[dash + 1..].parse::<u32>().ok()
        })
        .is_some_and(|index| index != 1)
}

/// Build a tiny GGUF v3 buffer for tests.
#[cfg(test)]
pub fn fixture_gguf(
    kv: &[(&str, FixtureKv)],
    tensors: &[(&str, u64)],
) -> (Vec<u8>, u64, u64) {
    let mut parts = Vec::new();
    fn u32b(parts: &mut Vec<u8>, v: u32) {
        parts.extend_from_slice(&v.to_le_bytes());
    }
    fn u64b(parts: &mut Vec<u8>, v: u64) {
        parts.extend_from_slice(&v.to_le_bytes());
    }
    fn strb(parts: &mut Vec<u8>, s: &str) {
        u64b(parts, s.len() as u64);
        parts.extend_from_slice(s.as_bytes());
    }
    u32b(&mut parts, GGUF_MAGIC);
    u32b(&mut parts, 3);
    u64b(&mut parts, tensors.len() as u64);
    u64b(&mut parts, kv.len() as u64);
    for (key, value) in kv {
        strb(&mut parts, key);
        match value {
            FixtureKv::U32(v) => {
                u32b(&mut parts, 4);
                u32b(&mut parts, *v);
            }
            FixtureKv::Str(v) => {
                u32b(&mut parts, 8);
                strb(&mut parts, v);
            }
        }
    }
    let mut offset = 0u64;
    for (name, size) in tensors {
        strb(&mut parts, name);
        u32b(&mut parts, 1);
        u64b(&mut parts, *size);
        u32b(&mut parts, 0);
        u64b(&mut parts, offset);
        offset += *size;
    }
    let header_len = parts.len() as u64;
    let data_start = ((header_len + 31) / 32) * 32;
    (parts, data_start, data_start + offset)
}

#[cfg(test)]
pub enum FixtureKv {
    U32(u32),
    Str(&'static str),
}

#[cfg(test)]
pub fn write_fixture(path: &Path, kv: &[(&str, FixtureKv)], tensors: &[(&str, u64)]) -> std::io::Result<u64> {
    let (buf, _, file_size) = fixture_gguf(kv, tensors);
    let mut out = buf;
    out.resize(file_size as usize, 0);
    std::fs::write(path, out)?;
    Ok(file_size)
}

#[allow(dead_code)]
fn _path_buf(p: PathBuf) -> PathBuf {
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn rejects_bad_magic_and_truncated_headers() {
        assert!(parse_gguf_header(b"XXXX", ParseOptions::default())
            .unwrap_err()
            .contains("bad magic"));
        let (buf, _, _) = fixture_gguf(&[("general.architecture", FixtureKv::Str("x"))], &[]);
        assert!(parse_gguf_header(&buf[..8], ParseOptions::default())
            .unwrap_err()
            .contains("truncated"));
        let truncated = parse_gguf_header(
            &buf[..buf.len().saturating_sub(2)],
            ParseOptions {
                allow_truncated: true,
                tensors: false,
            },
        )
        .unwrap();
        // A cut header is accepted, but never claims a tensor table.
        assert!(truncated.tensors.is_none());
    }

    #[test]
    fn reads_v3_metadata_types_and_tensor_table() {
        let kv = [
            ("general.architecture", FixtureKv::Str("x")),
            ("x.block_count", FixtureKv::U32(3)),
            ("x.nextn_predict_layers", FixtureKv::U32(1)),
        ];
        let tensors = [
            ("token_embd.weight", 100),
            ("blk.0.attn_q.weight", 10),
            ("blk.0.ffn_up_exps.weight", 40),
            ("blk.0.ffn_down_exps.weight", 40),
            ("blk.0.ffn_up_shexp.weight", 5),
            ("blk.1.ffn_gate_exps.weight", 30),
            ("blk.2.attn_q.weight", 7),
            ("output.weight", 50),
        ];
        let (buf, data_start, file_size) = fixture_gguf(&kv, &tensors);
        let header = parse_gguf_header(&buf, ParseOptions { tensors: true, allow_truncated: false }).unwrap();
        assert_eq!(header.data_start, Some(data_start));
        assert_eq!(header.tensors.as_ref().unwrap().len(), 8);
        assert_eq!(expert_bytes_per_block(&header, file_size, Some(3)), Some(vec![80, 30, 0]));
        assert_eq!(embedding_bytes(&header, file_size), Some(100));
        assert_eq!(unused_block_bytes(&header, file_size, Some(2)), Some(7));
    }

    #[test]
    fn reads_a_file_from_disk() {
        let dir = std::env::temp_dir().join(format!("lb-gguf-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("m.gguf");
        write_fixture(
            &path,
            &[
                ("general.architecture", FixtureKv::Str("qwen2")),
                ("general.name", FixtureKv::Str("tiny")),
                ("qwen2.block_count", FixtureKv::U32(2)),
                ("qwen2.embedding_length", FixtureKv::U32(8)),
            ],
            &[("token_embd.weight", 16), ("output.weight", 16)],
        )
        .unwrap();
        let meta = read_gguf_metadata(&path).unwrap();
        assert_eq!(meta.architecture, "qwen2");
        assert_eq!(meta.name, "tiny");
        assert_eq!(meta.block_count, Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn later_shards_are_recognised() {
        assert!(is_later_shard("model-00002-of-00003.gguf"));
        assert!(!is_later_shard("model-00001-of-00003.gguf"));
        assert!(!is_later_shard("model.gguf"));
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&GGUF_MAGIC.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        assert!(parse_gguf_header(&buf, ParseOptions::default())
            .unwrap_err()
            .contains("unsupported version"));
        let _ = std::io::sink().write_all(&[]);
    }
}
