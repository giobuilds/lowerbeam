//! Mixture-of-experts expert placement, matching the expert half of
//! Electron's `planner.ts`. The quant recommendation lives in the renderer
//! (`src/shared/moeFit.ts`), which is where the Downloads view uses it.

use crate::gguf::GgufMetadata;
use crate::vram_planner::active_parameters;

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
