//! VRAM estimates matching Electron's `planner.ts`.

use crate::gguf::GgufMetadata;
use crate::moe_fit::expert_placement;
use crate::types::VramPlanView;

const MIB: f64 = 1024.0 * 1024.0;
const BACKEND_OVERHEAD_MIB: f64 = 190.0;
pub const PROJECTOR_FACTOR: f64 = 1152.0 / 879.0;
const DRAFT_COMPUTE_SHARE: f64 = 0.65;
pub const DRAFT_MAX: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputeProfile {
    Classic,
    Modern,
}

#[derive(Debug, Clone)]
pub enum Speculation {
    Mtp,
    Ngram,
    Draft(GgufMetadata),
}

#[derive(Debug, Clone)]
pub struct PlanInput {
    pub meta: GgufMetadata,
    pub gpu_layers: i64,
    pub context_size: i64,
    pub cache_type_k: String,
    pub cache_type_v: String,
    pub ubatch: i64,
    pub parallel: i64,
    pub compute_profile: ComputeProfile,
    pub has_gpu_backend: bool,
    pub cpu_moe_layers: i64,
    pub speculative: Option<Speculation>,
    pub projector_bytes: Option<u64>,
}

#[cfg(test)]
impl PlanInput {
    pub fn simple(meta: GgufMetadata, gpu_layers: i64, context_size: i64, k: &str, v: &str) -> Self {
        Self {
            meta,
            gpu_layers,
            context_size,
            cache_type_k: k.into(),
            cache_type_v: v.into(),
            ubatch: 512,
            parallel: 1,
            compute_profile: ComputeProfile::Modern,
            has_gpu_backend: true,
            cpu_moe_layers: 0,
            speculative: None,
            projector_bytes: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ActiveParams {
    pub total: f64,
    /// Read for every token: for a mixture of experts, only the experts in use.
    pub active: f64,
    pub moe: bool,
    pub expert: f64,
    /// Of `active`, the share held in expert blocks.
    pub active_expert: f64,
}

pub fn kv_bytes_per_element(kind: &str) -> f64 {
    match kind {
        "f32" => 4.0,
        "f16" | "bf16" => 2.0,
        "q8_0" => 34.0 / 32.0,
        "q5_1" => 24.0 / 32.0,
        "q5_0" => 22.0 / 32.0,
        "iq4_nl" => 18.0 / 32.0,
        "q4_1" => 20.0 / 32.0,
        "q4_0" => 18.0 / 32.0,
        _ => 2.0,
    }
}

pub fn attention_layers(meta: &GgufMetadata) -> i64 {
    let blocks = (meta.block_count.unwrap_or(0) - meta.nextn_layers.unwrap_or(0)).max(0);
    let interval = meta.full_attention_interval.unwrap_or(1);
    if interval > 1 {
        blocks / interval
    } else {
        blocks
    }
}

pub fn kv_cache_bytes(
    meta: &GgufMetadata,
    context_size: i64,
    cache_type_k: &str,
    cache_type_v: &str,
    layers: Option<i64>,
) -> Option<f64> {
    let embedding = meta.embedding_length? as f64;
    let heads = meta.head_count? as f64;
    let kv_heads = meta.head_count_kv? as f64;
    meta.block_count?;
    if embedding == 0.0 || heads == 0.0 || kv_heads == 0.0 {
        return None;
    }
    let head_dim = meta.key_length.map(|n| n as f64).unwrap_or(embedding / heads);
    let embd_gqa = head_dim * kv_heads;
    let n = layers.unwrap_or_else(|| attention_layers(meta)) as f64;
    let cells = context_size as f64 * embd_gqa * n;
    Some(cells * kv_bytes_per_element(cache_type_k) + cells * kv_bytes_per_element(cache_type_v))
}

pub fn compute_buffer_bytes(meta: &GgufMetadata, ubatch: i64, profile: ComputeProfile) -> Option<f64> {
    if profile == ComputeProfile::Classic {
        let vocab = meta.vocab_size? as f64;
        return Some((vocab * ubatch as f64 * 4.0 * 1.05).round());
    }
    let embd = meta.embedding_length? as f64;
    let activations = embd * ubatch as f64 * 4.0 * 20.0;
    let logits = meta.vocab_size.unwrap_or(0) as f64 * 4.0;
    Some((activations + logits).round())
}

pub fn weight_bytes_on_gpu(meta: &GgufMetadata, gpu_layers: i64) -> f64 {
    let blocks = meta.block_count.unwrap_or(0);
    let units = blocks + 1;
    if units <= 1 {
        return if gpu_layers > 0 { meta.file_size as f64 } else { 0.0 };
    }
    let offloaded = gpu_layers.clamp(0, units);
    if offloaded == 0 {
        return 0.0;
    }
    let embd_params = meta.vocab_size.unwrap_or(0) as f64 * meta.embedding_length.unwrap_or(0) as f64;
    let embd_bytes = meta.embedding_bytes.map(|n| n as f64).unwrap_or_else(|| {
        if embd_params > 0.0 {
            if let Some(params) = meta.parameter_count {
                (meta.file_size as f64 * (embd_params / params)).min(meta.file_size as f64 * 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        }
    });
    let body = meta.file_size as f64 - embd_bytes - meta.unused_bytes.unwrap_or(0) as f64;
    let block_share = if blocks > 0 {
        (body * offloaded.min(blocks) as f64) / units as f64
    } else {
        0.0
    };
    let output_share = if offloaded > blocks { body / units as f64 } else { 0.0 };
    block_share + output_share
}

pub fn active_parameters(meta: &GgufMetadata) -> Option<ActiveParams> {
    let block_count = meta.block_count? as f64;
    let embd = meta.embedding_length? as f64;
    if block_count == 0.0 || embd == 0.0 {
        return None;
    }
    let heads = meta.head_count.unwrap_or(0) as f64;
    let kv_heads = meta.head_count_kv.unwrap_or(heads as i64) as f64;
    let key_dim = meta.key_length.map(|n| n as f64).unwrap_or(if heads > 0.0 { embd / heads } else { 0.0 });
    let value_dim = meta.value_length.map(|n| n as f64).unwrap_or(key_dim);
    let q_out = heads * key_dim;
    let kv_out = kv_heads * key_dim;
    let v_out = kv_heads * value_dim;
    let attn = if heads > 0.0 {
        embd * q_out + embd * kv_out + embd * v_out + heads * value_dim * embd
    } else {
        embd * embd * 4.0
    };
    let experts_total = meta.expert_count.unwrap_or(0) as f64;
    let experts_used = meta.expert_used_count.unwrap_or(0) as f64;
    let expert_ff = meta.expert_feed_forward_length.unwrap_or(0) as f64;
    let dense_ff = meta.feed_forward_length.unwrap_or(0) as f64;
    let moe = experts_total > 1.0 && experts_used > 0.0 && expert_ff > 0.0;
    let experts_per_layer = if moe { 3.0 * embd * expert_ff * experts_total } else { 0.0 };
    let active_experts_per_layer = if moe { 3.0 * embd * expert_ff * experts_used } else { 0.0 };
    let dense_per_layer = if moe { 0.0 } else { 3.0 * embd * dense_ff };
    let output = meta.vocab_size.unwrap_or(0) as f64 * embd;
    let total = block_count * (attn + dense_per_layer + experts_per_layer) + output;
    if total <= 0.0 {
        return None;
    }
    Some(ActiveParams {
        total,
        active: block_count * (attn + dense_per_layer + active_experts_per_layer) + output,
        moe,
        expert: block_count * experts_per_layer,
        active_expert: block_count * active_experts_per_layer,
    })
}

fn fmt_mib(n: f64) -> String {
    format!("{}", n.round() as i64)
}

pub fn recurrent_state_bytes(meta: &GgufMetadata, sequences: i64) -> f64 {
    let Some(ssm) = &meta.ssm else { return 0.0 };
    let blocks = meta.block_count.unwrap_or(0) - meta.nextn_layers.unwrap_or(0);
    let state_blocks = blocks - attention_layers(meta);
    if state_blocks <= 0 {
        return 0.0;
    }
    let heads = ssm.time_step_rank as f64;
    let value_dim = ssm.inner_size as f64 / heads.max(1.0);
    let state = heads * ssm.state_size as f64 * value_dim * 4.0;
    let conv = (ssm.conv_kernel as f64 - 1.0) * (ssm.inner_size as f64 + 2.0 * ssm.group_count as f64 * ssm.state_size as f64) * 4.0;
    state_blocks as f64 * (state + conv) * sequences.max(1) as f64
}

pub fn speculation_bytes(input: &PlanInput, spec: &Speculation) -> (f64, String) {
    let meta = &input.meta;
    let context_size = if input.context_size > 0 {
        input.context_size
    } else {
        meta.context_length.unwrap_or(0)
    };
    let compute = compute_buffer_bytes(meta, input.ubatch, input.compute_profile).unwrap_or(0.0);
    match spec {
        Speculation::Ngram => (
            crate::speculation::NGRAM_MIB * MIB,
            format!("speculation: n-gram lookup, ~{} MiB", crate::speculation::NGRAM_MIB as i64),
        ),
        Speculation::Mtp => {
            let heads = meta.unused_bytes.unwrap_or(0) as f64;
            let kv = kv_cache_bytes(
                meta,
                context_size,
                &input.cache_type_k,
                &input.cache_type_v,
                Some(meta.nextn_layers.unwrap_or(1)),
            )
            .unwrap_or(0.0);
            let states = recurrent_state_bytes(meta, input.parallel) * DRAFT_MAX;
            let draft_compute = 2.0 * compute * DRAFT_COMPUTE_SHARE;
            let bytes = heads + kv + states + draft_compute;
            let mut note = format!(
                "speculation: the model's MTP head {} + its cache {}",
                fmt_mib(heads / MIB),
                fmt_mib(kv / MIB)
            );
            if states > 0.0 {
                note.push_str(&format!(" + {} more recurrent states {}", DRAFT_MAX as i64, fmt_mib(states / MIB)));
            }
            note.push_str(&format!(" + 2 draft compute buffers {} MiB", fmt_mib(draft_compute / MIB)));
            (bytes, note)
        }
        Speculation::Draft(draft_meta) => {
            let mut draft_input = input.clone();
            draft_input.meta = draft_meta.clone();
            draft_input.gpu_layers = 999;
            draft_input.cpu_moe_layers = 0;
            draft_input.speculative = None;
            let draft = plan_vram(&draft_input, None);
            let bytes = (draft.total_mi_b - draft.backend_overhead_mi_b) * MIB;
            (
                bytes,
                format!(
                    "speculation: draft model {} {} MiB (weights, cache, compute)",
                    if draft_meta.name.is_empty() { "model" } else { &draft_meta.name },
                    fmt_mib(bytes / MIB)
                ),
            )
        }
    }
}

pub fn plan_vram(input: &PlanInput, free_mib: Option<f64>) -> VramPlanView {
    let meta = &input.meta;
    let context_size = if input.context_size > 0 {
        input.context_size
    } else {
        meta.context_length.unwrap_or(0)
    };
    let parallel = input.parallel.max(1);
    let total_layers = meta.block_count.unwrap_or(0) + 1;
    let offloaded_layers = input.gpu_layers.clamp(0, total_layers);
    let any_offload = offloaded_layers > 0;
    let experts = expert_placement(meta, offloaded_layers.min(meta.block_count.unwrap_or(0)), input.cpu_moe_layers);
    let weights = (weight_bytes_on_gpu(meta, input.gpu_layers) - experts.off_gpu_bytes).max(0.0);
    let cached = attention_layers(meta);
    let kv_layers = ((cached as f64 * offloaded_layers as f64) / meta.block_count.unwrap_or(1).max(1) as f64).round() as i64;
    let kv_layers = kv_layers.min(cached);
    let kv = kv_cache_bytes(meta, context_size, &input.cache_type_k, &input.cache_type_v, Some(kv_layers)).unwrap_or(0.0);
    let context_per_slot = context_size / parallel;
    let compute = if any_offload {
        compute_buffer_bytes(meta, input.ubatch, input.compute_profile).unwrap_or(0.0)
    } else {
        0.0
    };
    let overhead = if any_offload && input.has_gpu_backend {
        BACKEND_OVERHEAD_MIB
    } else {
        0.0
    };
    let spec = if any_offload {
        input.speculative.as_ref().map(|spec| speculation_bytes(input, spec))
    } else {
        None
    };
    let projector = if any_offload {
        input.projector_bytes.unwrap_or(0) as f64 * PROJECTOR_FACTOR
    } else {
        0.0
    };
    let weights_mib = weights / MIB;
    let kv_mib = kv / MIB;
    let compute_mib = compute / MIB;
    let speculation_mib = spec.as_ref().map(|(b, _)| *b).unwrap_or(0.0) / MIB;
    let projector_mib = projector / MIB;
    let total = weights_mib + kv_mib + compute_mib + overhead + speculation_mib + projector_mib;

    let mut notes = Vec::new();
    notes.push(format!(
        "weights: {} MiB x {offloaded_layers}/{total_layers} layers",
        fmt_mib(meta.file_size as f64 / MIB)
    ));
    if experts.on_cpu_blocks > 0 {
        let which = if experts.on_cpu_blocks == experts.moe_blocks.unwrap_or(0) {
            "every".to_string()
        } else {
            format!("the first {}", experts.on_cpu_blocks)
        };
        let plural = if experts.on_cpu_blocks == 1 { "" } else { "s" };
        let source = if meta.expert_bytes_per_block.is_some() {
            "from the tensor table"
        } else {
            "estimated from the parameter share"
        };
        notes.push(format!(
            "experts of {which} layer{plural} in system RAM: {} MiB, {source}",
            fmt_mib(experts.on_cpu_bytes / MIB)
        ));
    }
    if input.context_size <= 0 && context_size > 0 {
        notes.push(format!("context 0 means the model's trained length: {context_size} tokens"));
    }
    if kv > 0.0 && meta.embedding_length.is_some() && meta.head_count.is_some() && meta.head_count_kv.is_some() {
        let head_dim = meta.key_length.unwrap_or(0) as f64;
        let head_dim = if meta.key_length.is_some() {
            head_dim
        } else {
            meta.embedding_length.unwrap() as f64 / meta.head_count.unwrap() as f64
        };
        let interval = meta.full_attention_interval.unwrap_or(1);
        let cache_note = if interval > 1 {
            format!(" (one in {interval} holds a cache)")
        } else {
            String::new()
        };
        notes.push(format!(
            "KV: 2 x {kv_layers} layers{cache_note} x {context_size} ctx x {} embd_gqa ({}/{})",
            (head_dim * meta.head_count_kv.unwrap() as f64) as i64,
            input.cache_type_k,
            input.cache_type_v
        ));
        if parallel > 1 {
            notes.push(format!("split across {parallel} slots: {context_per_slot} tokens per conversation"));
        }
    }
    if compute > 0.0 {
        notes.push(if input.compute_profile == ComputeProfile::Classic {
            format!(
                "compute: {} vocab x {} ubatch x 4 bytes",
                meta.vocab_size.unwrap_or(0),
                input.ubatch
            )
        } else {
            format!("compute: activations for {} ubatch (logits only for emitted tokens)", input.ubatch)
        });
    }
    if let Some((_, note)) = &spec {
        notes.push(note.clone());
    }
    if projector > 0.0 {
        notes.push(format!(
            "vision projector on the GPU: {} MiB, its weights and what it reserves to read an image",
            fmt_mib(projector / MIB)
        ));
    }
    if overhead > 0.0 {
        notes.push(format!("GPU backend reserve: ~{} MiB before any model data", overhead as i64));
    }

    let mut max_gpu_layers = None;
    if let Some(free) = free_mib {
        max_gpu_layers = Some(0);
        for n in (0..=total_layers).rev() {
            let mut trial = input.clone();
            trial.gpu_layers = n;
            if plan_vram(&trial, None).total_mi_b <= free {
                max_gpu_layers = Some(n);
                break;
            }
        }
    }

    VramPlanView {
        offloaded_layers,
        total_layers,
        weights_mi_b: weights_mib,
        kv_cache_mi_b: kv_mib,
        compute_mi_b: compute_mib,
        backend_overhead_mi_b: overhead,
        total_mi_b: total,
        free_mi_b: free_mib,
        fits: free_mib.map(|free| total <= free),
        max_gpu_layers,
        context_per_slot,
        slots: parallel,
        moe_blocks: experts.moe_blocks,
        experts_on_cpu_mi_b: experts.on_cpu_bytes / MIB,
        notes,
        speculation_mi_b: speculation_mib,
        projector_mi_b: projector_mib,
    }
}

/// Refuses a launch that cannot fit. `lowerbeam serve` has nobody to ask.
pub fn unfit_reason(plan: &VramPlanView, model_name: &str) -> Option<String> {
    if plan.fits != Some(false) || plan.free_mi_b.is_none() {
        return None;
    }
    Some(format!(
        "{model_name} needs about {} MiB of VRAM and this card has {} MiB free, so it was not started.",
        plan.total_mi_b.round() as i64,
        plan.free_mi_b.unwrap().round() as i64
    ))
}

pub fn router_worst_case(plans: &[(String, f64)], models_max: i64, free_mib: Option<f64>) -> (Vec<String>, f64, Option<bool>) {
    let mut largest = plans.to_vec();
    largest.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    largest.truncate(models_max.max(1) as usize);
    let worst: f64 = largest.iter().map(|(_, mib)| *mib).sum();
    (
        largest.into_iter().map(|(id, _)| id).collect(),
        worst,
        free_mib.map(|free| worst <= free),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::GgufMetadata;

    fn qwen() -> GgufMetadata {
        GgufMetadata {
            path: "/fixture/qwen2.5-0.5b-instruct-q4_k_m.gguf".into(),
            file_name: "qwen2.5-0.5b-instruct-q4_k_m.gguf".into(),
            file_size: 491_400_032,
            architecture: "qwen2".into(),
            name: "qwen2.5-0.5b-instruct".into(),
            block_count: Some(24),
            context_length: Some(32768),
            embedding_length: Some(896),
            head_count: Some(14),
            head_count_kv: Some(2),
            quant: Some("Q4_K_M".into()),
            parameter_count: Some(630_000_000.0),
            has_chat_template: true,
            vocab_size: Some(151936),
            is_projector: false,
            feed_forward_length: Some(4864),
            key_length: None,
            value_length: None,
            full_attention_interval: None,
            nextn_layers: None,
            ssm: None,
            tokenizer_model: None,
            tokenizer_pre: None,
            expert_count: None,
            expert_used_count: None,
            expert_feed_forward_length: None,
            expert_bytes_per_block: None,
            embedding_bytes: None,
            unused_bytes: None,
        }
    }

    #[test]
    fn kv_cache_matches_llama_cpp() {
        let meta = qwen();
        let kv = kv_cache_bytes(&meta, 4096, "f16", "f16", None).unwrap() / MIB;
        assert!((kv - 48.00).abs() < 0.01);
        let multi = plan_vram(
            &{
                let mut input = PlanInput::simple(meta.clone(), 999, 16384, "f16", "f16");
                input.parallel = 4;
                input
            },
            Some(8142.0),
        );
        assert!((multi.kv_cache_mi_b - 192.00).abs() < 0.01);
        assert_eq!(multi.context_per_slot, 4096);
    }

    #[test]
    fn hybrid_attention_and_zero_context() {
        let mut hybrid = qwen();
        hybrid.architecture = "qwen35".into();
        hybrid.block_count = Some(33);
        hybrid.nextn_layers = Some(1);
        hybrid.full_attention_interval = Some(4);
        hybrid.embedding_length = Some(4096);
        hybrid.head_count = Some(16);
        hybrid.head_count_kv = Some(4);
        hybrid.key_length = Some(256);
        hybrid.value_length = Some(256);
        hybrid.context_length = Some(262144);
        assert_eq!(attention_layers(&hybrid), 8);
        let trained = plan_vram(&PlanInput::simple(hybrid, 999, 0, "f16", "f16"), Some(8142.0));
        assert_eq!(trained.kv_cache_mi_b.round() as i64, 8192);
        assert!(trained.notes.iter().any(|n| n.contains("trained length")));
        assert_eq!(trained.fits, Some(false));
        assert!(unfit_reason(&trained, "Ornith.gguf").unwrap().contains("Ornith.gguf needs about"));
    }

    #[test]
    fn ngl_zero_costs_nothing_and_cpu_build_has_no_reserve() {
        let meta = qwen();
        let zero = plan_vram(&PlanInput::simple(meta.clone(), 0, 4096, "f16", "f16"), Some(8142.0));
        assert_eq!(zero.total_mi_b, 0.0);
        let mut cpu = PlanInput::simple(meta, 999, 4096, "f16", "f16");
        cpu.has_gpu_backend = false;
        assert_eq!(plan_vram(&cpu, None).backend_overhead_mi_b, 0.0);
    }
}
