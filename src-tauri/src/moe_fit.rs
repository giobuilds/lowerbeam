//! Mixture-of-experts quant recommendation and expert placement, matching
//! Electron's `moeFit.ts` and the expert half of `planner.ts`.

use crate::gguf::GgufMetadata;
use crate::vram_planner::active_parameters;

pub const HYBRID_Q4_CARD_MIB: f64 = 10.0 * 1024.0;
pub const HYBRID_SMALL_CARD_MIB: f64 = 7.0 * 1024.0;

const Q4_PREFERENCE: &[&str] = &["Q4_K_M", "Q4_K", "Q4_K_S", "IQ4_XS", "Q4_0", "Q4_1"];
const SMALL_PREFERENCE: &[&str] = &[
    "IQ2_M", "Q3_K_M", "IQ3_M", "Q3_K_S", "IQ3_XS", "IQ2_S", "IQ2_XS", "Q2_K", "Q3_K_L",
];

#[derive(Debug, Clone)]
pub struct RecommendFile {
    pub path: String,
    pub size: u64,
    pub is_projector: bool,
    pub is_draft: bool,
}

pub fn quant_token(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let at_boundary = i == 0 || matches!(bytes[i - 1], b'.' | b'-' | b'_');
        if at_boundary {
            if let Some(token) = take_quant(&path[i..]) {
                return Some(token.to_ascii_uppercase());
            }
        }
        i += 1;
    }
    None
}

fn take_quant(rest: &str) -> Option<String> {
    let upper = rest.to_ascii_uppercase();
    for prefix in ["IQ", "Q"] {
        if let Some(after) = upper.strip_prefix(prefix) {
            if after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let mut end = prefix.len();
                for ch in rest[prefix.len()..].chars() {
                    if ch.is_ascii_alphanumeric() || ch == '_' {
                        end += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                return Some(rest[..end].to_string());
            }
        }
    }
    for exact in ["F16", "BF16", "F32"] {
        if upper.starts_with(exact) {
            let next = rest[exact.len()..].chars().next();
            if next.is_none() || !next.unwrap().is_ascii_alphanumeric() {
                return Some(rest[..exact.len()].to_string());
            }
        }
    }
    None
}

pub fn recommended_quant(
    files: &[RecommendFile],
    fits: &std::collections::HashMap<String, String>,
    card_mib: Option<f64>,
) -> Option<String> {
    let chat: Vec<&RecommendFile> = files
        .iter()
        .filter(|file| !file.is_projector && !file.is_draft)
        .collect();
    let full: Vec<&RecommendFile> = chat
        .iter()
        .copied()
        .filter(|file| fits.get(&file.path).map(String::as_str) == Some("full"))
        .collect();
    if !full.is_empty() {
        return full
            .into_iter()
            .max_by_key(|file| file.size)
            .map(|file| file.path.clone());
    }
    let card = card_mib?;
    if card < HYBRID_SMALL_CARD_MIB {
        return None;
    }
    let hybrid: Vec<&RecommendFile> = chat
        .into_iter()
        .filter(|file| fits.get(&file.path).map(String::as_str) == Some("hybrid"))
        .collect();
    if hybrid.is_empty() {
        return None;
    }
    let preference = if card >= HYBRID_Q4_CARD_MIB {
        Q4_PREFERENCE
    } else {
        SMALL_PREFERENCE
    };
    for quant in preference {
        if let Some(hit) = hybrid.iter().find(|file| quant_token(&file.path).as_deref() == Some(*quant)) {
            return Some(hit.path.clone());
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub struct ExpertPlacement {
    pub moe_blocks: Option<i64>,
    pub on_cpu_blocks: i64,
    pub on_cpu_bytes: f64,
    pub off_gpu_bytes: f64,
}

/// `-ngl` offloads the last layers and `--n-cpu-moe` keeps the first N layers'
/// experts on the CPU, so the experts that leave VRAM are the overlap.
pub fn expert_placement(meta: &GgufMetadata, offloaded_blocks: i64, cpu_moe_layers: i64) -> ExpertPlacement {
    let blocks = meta.block_count.unwrap_or(0);
    let params = active_parameters(meta);
    let measured = meta
        .expert_bytes_per_block
        .as_ref()
        .filter(|bytes| bytes.len() as i64 == blocks);
    let moe = params.as_ref().map(|p| p.moe).unwrap_or(false);
    if (!moe && measured.is_none()) || blocks <= 0 {
        return ExpertPlacement {
            moe_blocks: None,
            on_cpu_blocks: 0,
            on_cpu_bytes: 0.0,
            off_gpu_bytes: 0.0,
        };
    }
    let estimate = params
        .as_ref()
        .filter(|p| p.moe && p.total > 0.0)
        .map(|p| (meta.file_size as f64 * (p.expert / p.total)) / blocks as f64)
        .unwrap_or(0.0);
    let bytes_of = |b: i64| -> f64 {
        measured
            .and_then(|rows| rows.get(b as usize).copied())
            .map(|n| n as f64)
            .unwrap_or(estimate)
    };
    let on_cpu_blocks = if cpu_moe_layers == -1 {
        blocks
    } else {
        cpu_moe_layers.clamp(0, blocks)
    };
    let first_on_gpu = blocks - offloaded_blocks.clamp(0, blocks);
    let mut on_cpu_bytes = 0.0;
    let mut off_gpu_bytes = 0.0;
    for b in 0..on_cpu_blocks {
        on_cpu_bytes += bytes_of(b);
        if b >= first_on_gpu {
            off_gpu_bytes += bytes_of(b);
        }
    }
    ExpertPlacement {
        moe_blocks: Some(blocks),
        on_cpu_blocks,
        on_cpu_bytes,
        off_gpu_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::GgufMetadata;
    use std::collections::HashMap;

    fn file(path: &str, size: u64) -> RecommendFile {
        RecommendFile {
            path: path.into(),
            size,
            is_projector: path.contains("mmproj"),
            is_draft: path.contains("mtp"),
        }
    }

    #[test]
    fn recommends_full_then_hybrid_sweet_spot() {
        let files = vec![
            file("Qwen3.8-35B-A3B-IQ2_M.gguf", 12),
            file("Qwen3.8-35B-A3B-Q3_K_M.gguf", 16),
            file("Qwen3.8-35B-A3B-Q4_K_M.gguf", 20),
            file("mmproj-Qwen3.8.gguf", 1),
        ];
        let mut hybrid = HashMap::new();
        hybrid.insert("Qwen3.8-35B-A3B-IQ2_M.gguf".into(), "hybrid".into());
        hybrid.insert("Qwen3.8-35B-A3B-Q3_K_M.gguf".into(), "hybrid".into());
        hybrid.insert("Qwen3.8-35B-A3B-Q4_K_M.gguf".into(), "hybrid".into());
        hybrid.insert("mmproj-Qwen3.8.gguf".into(), "full".into());
        assert_eq!(
            recommended_quant(&files, &hybrid, Some(8192.0)).as_deref(),
            Some("Qwen3.8-35B-A3B-IQ2_M.gguf")
        );
        assert_eq!(
            recommended_quant(&files, &hybrid, Some(12288.0)).as_deref(),
            Some("Qwen3.8-35B-A3B-Q4_K_M.gguf")
        );
        let mut with_full = hybrid.clone();
        with_full.insert("Qwen3.8-35B-A3B-Q3_K_M.gguf".into(), "full".into());
        with_full.insert("Qwen3.8-35B-A3B-Q4_K_M.gguf".into(), "full".into());
        assert_eq!(
            recommended_quant(&files, &with_full, Some(8192.0)).as_deref(),
            Some("Qwen3.8-35B-A3B-Q4_K_M.gguf")
        );
    }

    fn moe_meta() -> GgufMetadata {
        GgufMetadata {
            path: "/m.gguf".into(),
            file_name: "m.gguf".into(),
            file_size: 200 * 1024 * 1024,
            architecture: "x".into(),
            name: "m".into(),
            block_count: Some(4),
            context_length: Some(512),
            embedding_length: Some(64),
            head_count: Some(4),
            head_count_kv: Some(4),
            quant: None,
            parameter_count: None,
            has_chat_template: false,
            vocab_size: Some(0),
            is_projector: false,
            feed_forward_length: Some(32),
            key_length: None,
            value_length: None,
            full_attention_interval: None,
            nextn_layers: None,
            ssm: None,
            tokenizer_model: None,
            tokenizer_pre: None,
            expert_count: Some(8),
            expert_used_count: Some(2),
            expert_feed_forward_length: Some(32),
            expert_bytes_per_block: Some(vec![
                10 * 1024 * 1024,
                20 * 1024 * 1024,
                30 * 1024 * 1024,
                40 * 1024 * 1024,
            ]),
            embedding_bytes: Some(0),
            unused_bytes: None,
        }
    }

    #[test]
    fn expert_placement_matches_electron() {
        let meta = moe_meta();
        assert_eq!(expert_placement(&meta, 2, 3).off_gpu_bytes, 30.0 * 1024.0 * 1024.0);
        let dense = GgufMetadata {
            expert_count: None,
            expert_used_count: None,
            expert_feed_forward_length: None,
            expert_bytes_per_block: None,
            ..moe_meta()
        };
        assert!(expert_placement(&dense, 4, -1).moe_blocks.is_none());
    }
}
