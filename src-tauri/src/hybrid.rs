//! What `lowerbeam serve` changes about a saved launch before replaying it,
//! and when it refuses to replay it at all.
//!
//! The window shows the user an estimate and lets them decide. A headless
//! start has nobody to ask, so it decides the two cases that are not a
//! judgement call: a launch that cannot fit is not started, and a mixture of
//! experts that does not fit in VRAM goes to the setup that runs on a small
//! card instead of the slow partial offload a replay would give.

use crate::gguf::GgufMetadata;
use crate::types::LaunchConfig;
use crate::vram_planner::{kv_cache_bytes, plan_vram, unfit_reason, ComputeProfile, PlanInput};

const MIB: f64 = 1024.0 * 1024.0;
/// Same share of system RAM the speed estimate treats as usable.
const RAM_SHARE: f64 = 0.65;
/// The context the estimates assume.
const CONTEXT_FOR_ESTIMATE: i64 = 4096;

#[derive(Debug, Clone)]
pub struct HybridChoice {
    pub config: LaunchConfig,
    /// Printed before the model loads. None when the saved launch is left as it is.
    pub note: Option<String>,
}

fn untouched(config: &LaunchConfig) -> HybridChoice {
    HybridChoice {
        config: config.clone(),
        note: None,
    }
}

/// A saved launch that never moved experts off the GPU, for a mixture of
/// experts that does not fit in VRAM.
///
/// A launch that already chose a placement is not touched, and neither is a
/// model that fits on the GPU or that is larger than VRAM and system RAM
/// together.
pub fn with_hybrid_experts(
    config: &LaunchConfig,
    meta: &GgufMetadata,
    free_mib: Option<f64>,
    ram_bytes: u64,
    flags: &[String],
    compute: ComputeProfile,
) -> HybridChoice {
    if config.cpu_moe_layers != 0 {
        return untouched(config);
    }
    let has = |flag: &str| flags.iter().any(|f| f == flag);
    let all = has("--cpu-moe");
    if !all && !has("--n-cpu-moe") {
        return untouched(config);
    }
    if meta.expert_count.unwrap_or(0) < 2 {
        return untouched(config);
    }
    let Some(free_mib) = free_mib else { return untouched(config) };

    let full = plan_vram(
        &PlanInput {
            meta: meta.clone(),
            gpu_layers: 999,
            context_size: if config.context_size > 0 { config.context_size } else { CONTEXT_FOR_ESTIMATE },
            cache_type_k: config.cache_type_k.clone(),
            cache_type_v: config.cache_type_v.clone(),
            ubatch: 512,
            parallel: config.parallel,
            compute_profile: compute,
            has_gpu_backend: true,
            cpu_moe_layers: 0,
            speculative: None,
            projector_bytes: None,
        },
        Some(free_mib),
    );
    if full.fits != Some(false) {
        return untouched(config);
    }
    if meta.file_size as f64 > free_mib * MIB + ram_bytes as f64 * RAM_SHARE {
        return untouched(config);
    }

    let cpu_moe_layers = if all { -1 } else { meta.block_count.unwrap_or(1).max(1) };
    let mut next = config.clone();
    next.cpu_moe_layers = cpu_moe_layers;
    let mut cache = "";
    // Quantised KV needs flash attention, or llama.cpp cannot create the context.
    if config.cache_type_k == "f16"
        && config.cache_type_v == "f16"
        && has("--flash-attn")
        && hybrid_kv_note(meta, free_mib).is_some()
    {
        next.cache_type_k = "q8_0".into();
        next.cache_type_v = "q8_0".into();
        next.flash_attn = true;
        cache = " KV cache is q8_0 so the trained context does not fill the card.";
    }
    let name = if meta.name.is_empty() { &meta.file_name } else { &meta.name };
    let placement = if cpu_moe_layers == -1 {
        "--cpu-moe".to_string()
    } else {
        format!("--n-cpu-moe {cpu_moe_layers}")
    };
    HybridChoice {
        config: next,
        note: Some(format!(
            "{name} does not fit in {} MiB of VRAM. Serving with experts in system RAM ({placement}).{cache}",
            group(free_mib.round() as i64)
        )),
    }
}

/// The speed figure is for a short context. The KV cache of a long trained
/// context stays on the GPU with the attention, and on a small card it can
/// cost more than the expert weights that were moved to system RAM.
pub fn hybrid_kv_note(meta: &GgufMetadata, free_mib: f64) -> Option<String> {
    let trained = meta.context_length.filter(|n| *n >= 32_768)?;
    let kv = kv_cache_bytes(meta, trained, "f16", "f16", None);
    let q8 = kv_cache_bytes(meta, trained, "q8_0", "q8_0", None);
    let Some(kv) = kv else {
        return Some(format!(
            "Estimate is for {} tokens. The trained {}-token context keeps its KV cache on the GPU, \
             which can erase the hybrid speed. A shorter context or q8_0 KV keeps it.",
            group(CONTEXT_FOR_ESTIMATE),
            group(trained)
        ));
    };
    let kv_mib = kv / MIB;
    if kv_mib < 1024.0 && kv_mib < free_mib * 0.35 {
        return None;
    }
    let q8_text = q8
        .map(|bytes| format!(" ({} MiB at q8_0)", group((bytes / MIB).round() as i64)))
        .unwrap_or_default();
    Some(format!(
        "Estimate is for {} tokens. The trained {}-token context needs about {} MiB of f16 KV cache{q8_text}, \
         on the GPU, which can erase the hybrid speed.",
        group(CONTEXT_FOR_ESTIMATE),
        group(trained),
        group(kv_mib.round() as i64)
    ))
}

/// Why this launch must not start, or None. Auto-fit is llama.cpp's own
/// decision, so the estimate is not used to refuse it, and without a reading
/// of the card there is nothing to compare against.
pub fn unfit_launch(
    config: &LaunchConfig,
    meta: &GgufMetadata,
    free_mib: Option<f64>,
    compute: ComputeProfile,
) -> Option<String> {
    if config.auto_fit {
        return None;
    }
    let plan = plan_vram(
        &PlanInput {
            meta: meta.clone(),
            gpu_layers: config.gpu_layers,
            context_size: config.context_size,
            cache_type_k: config.cache_type_k.clone(),
            cache_type_v: config.cache_type_v.clone(),
            ubatch: 512,
            parallel: config.parallel,
            compute_profile: compute,
            has_gpu_backend: free_mib.is_some(),
            cpu_moe_layers: config.cpu_moe_layers,
            speculative: None,
            projector_bytes: None,
        },
        free_mib,
    );
    let name = std::path::Path::new(&config.model_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| config.model_path.clone());
    unfit_reason(&plan, &name)
}

/// 12345 as "12,345", the way the window writes MiB.
fn group(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        out.insert(0, '-');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn flags(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn config() -> LaunchConfig {
        serde_json::from_value(serde_json::json!({
            "modelPath": "/models/Big-MoE-Q4.gguf", "autoFit": false, "gpuLayers": 99, "contextSize": 8192,
            "flashAttn": false, "noWarmup": false, "cacheTypeK": "f16", "cacheTypeV": "f16",
            "parallel": 1, "threads": -1, "mmprojPath": null
        }))
        .unwrap()
    }

    /// A 20 GiB mixture of experts with a 262,144-token trained context.
    fn moe() -> GgufMetadata {
        GgufMetadata {
            path: "/models/Big-MoE-Q4.gguf".into(),
            file_name: "Big-MoE-Q4.gguf".into(),
            file_size: 20 * GIB,
            architecture: "x".into(),
            name: "Big MoE".into(),
            block_count: Some(40),
            context_length: Some(262_144),
            embedding_length: Some(2048),
            head_count: Some(16),
            head_count_kv: Some(4),
            feed_forward_length: Some(512),
            expert_count: Some(64),
            expert_used_count: Some(8),
            expert_feed_forward_length: Some(512),
            ..Default::default()
        }
    }

    const FREE: Option<f64> = Some(7000.0);

    fn choose(config: &LaunchConfig, meta: &GgufMetadata, free: Option<f64>, ram: u64, f: &[&str]) -> HybridChoice {
        with_hybrid_experts(config, meta, free, ram, &flags(f), ComputeProfile::Modern)
    }

    #[test]
    fn a_moe_that_does_not_fit_goes_to_system_ram_and_says_so() {
        let choice = choose(&config(), &moe(), FREE, 32 * GIB, &["--cpu-moe", "--flash-attn"]);
        assert_eq!(choice.config.cpu_moe_layers, -1);
        let note = choice.note.unwrap();
        assert!(note.contains("Big MoE does not fit in 7,000 MiB of VRAM"), "{note}");
        assert!(note.contains("--cpu-moe"), "{note}");
        // The trained context would fill the card at f16, so the cache is quantised.
        assert_eq!((choice.config.cache_type_k.as_str(), choice.config.cache_type_v.as_str()), ("q8_0", "q8_0"));
        assert!(choice.config.flash_attn);
        assert!(note.contains("KV cache is q8_0"), "{note}");
    }

    #[test]
    fn only_the_counted_flag_offloads_every_block_by_count_and_keeps_the_cache_without_flash_attention() {
        let choice = choose(&config(), &moe(), FREE, 32 * GIB, &["--n-cpu-moe"]);
        assert_eq!(choice.config.cpu_moe_layers, 40);
        assert!(choice.note.unwrap().contains("--n-cpu-moe 40"));
        assert_eq!(choice.config.cache_type_k, "f16");
        assert!(!choice.config.flash_attn);
    }

    #[test]
    fn a_launch_that_chose_a_placement_is_left_alone() {
        let mut chosen = config();
        chosen.cpu_moe_layers = 12;
        let choice = choose(&chosen, &moe(), FREE, 32 * GIB, &["--cpu-moe"]);
        assert_eq!(choice.config, chosen);
        assert!(choice.note.is_none());
    }

    #[test]
    fn nothing_changes_without_the_flag_a_moe_a_reading_or_a_misfit() {
        let saved = config();
        let none = |choice: HybridChoice| {
            assert_eq!(choice.config, saved);
            assert!(choice.note.is_none());
        };
        none(choose(&saved, &moe(), FREE, 32 * GIB, &["--flash-attn"]));
        let dense = GgufMetadata { expert_count: None, ..moe() };
        none(choose(&saved, &dense, FREE, 32 * GIB, &["--cpu-moe"]));
        let one = GgufMetadata { expert_count: Some(1), ..moe() };
        none(choose(&saved, &one, FREE, 32 * GIB, &["--cpu-moe"]));
        none(choose(&saved, &moe(), None, 32 * GIB, &["--cpu-moe"]));
        // It fits on the card.
        let small = GgufMetadata { file_size: GIB, ..moe() };
        none(choose(&saved, &small, FREE, 32 * GIB, &["--cpu-moe"]));
        // It is larger than the card and the usable share of RAM together.
        none(choose(&saved, &moe(), FREE, 8 * GIB, &["--cpu-moe"]));
    }

    #[test]
    fn the_long_context_note_is_for_long_trained_contexts_that_cost_real_memory() {
        let note = hybrid_kv_note(&moe(), 7000.0).unwrap();
        assert!(note.contains("262,144-token context"), "{note}");
        assert!(note.contains("MiB at q8_0"), "{note}");
        let short = GgufMetadata { context_length: Some(8192), ..moe() };
        assert_eq!(hybrid_kv_note(&short, 7000.0), None);
        let cheap = GgufMetadata {
            context_length: Some(32_768),
            block_count: Some(2),
            embedding_length: Some(64),
            head_count: Some(4),
            head_count_kv: Some(1),
            ..moe()
        };
        assert_eq!(hybrid_kv_note(&cheap, 7000.0), None);
        // Without the shape of the cache the estimate can only warn.
        let unknown = GgufMetadata { head_count_kv: None, ..moe() };
        assert!(hybrid_kv_note(&unknown, 7000.0).unwrap().contains("keeps its KV cache on the GPU"));
    }

    #[test]
    fn a_launch_that_cannot_fit_is_refused_by_name() {
        let reason = unfit_launch(&config(), &moe(), FREE, ComputeProfile::Modern).unwrap();
        assert!(reason.starts_with("Big-MoE-Q4.gguf needs about"), "{reason}");
        assert!(reason.contains("7000 MiB free"), "{reason}");
        assert!(reason.ends_with("so it was not started."), "{reason}");
    }

    #[test]
    fn auto_fit_a_missing_reading_and_a_fit_are_never_refused() {
        let mut auto = config();
        auto.auto_fit = true;
        assert_eq!(unfit_launch(&auto, &moe(), FREE, ComputeProfile::Modern), None);
        assert_eq!(unfit_launch(&config(), &moe(), None, ComputeProfile::Modern), None);
        let small = GgufMetadata { file_size: 64 * 1024 * 1024, ..moe() };
        assert_eq!(unfit_launch(&config(), &small, FREE, ComputeProfile::Modern), None);
    }

    #[test]
    fn mib_are_written_with_separators() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(7000), "7,000");
        assert_eq!(group(1_234_567), "1,234,567");
    }
}
