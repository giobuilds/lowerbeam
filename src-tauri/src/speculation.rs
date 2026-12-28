//! Task-aware speculative decoding.
//!
//! Auto turns on lightweight n-gram lookup for coding edits, and stays off
//! for prose chat unless a measurement showed that kind of speculation did
//! not slow the story down. An explicit Off, MTP, n-gram or draft choice
//! always wins. Automatic speculation is refused when enabling it would
//! shrink the fitted context below the floor coding runs need.

use crate::gguf::GgufMetadata;
use crate::types::LaunchConfig;
use crate::vram_planner::{plan_vram, ComputeProfile, PlanInput, Speculation};
use serde_json::Value;

/// The context a coding run needs, from the capability record's measurements.
pub const CONTEXT_FLOOR: i64 = 16384;
/// N-gram lookup's measured VRAM, even though it loads no extra model.
pub const NGRAM_MIB: f64 = 16.0;
/// The free memory llama.cpp's own --fit keeps in hand.
pub const FIT_MARGIN_MIB: f64 = 1024.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Chat,
    CodingEdit,
}

impl Task {
    pub fn for_coding_mode(mode: &str) -> Self {
        if mode == "edit" || mode == "run" {
            Task::CodingEdit
        } else {
            Task::Chat
        }
    }
}

#[derive(Debug, Clone)]
pub struct Measurement {
    pub mode: String,
    pub code_without: f64,
    pub code_with: f64,
    pub prose_without: f64,
    pub prose_with: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub mode: String,
    pub reason: String,
}

pub fn is_auto(setting: &Option<String>) -> bool {
    match setting.as_deref() {
        None | Some("") | Some("auto") => true,
        _ => false,
    }
}

pub fn is_concrete(mode: &str) -> bool {
    matches!(mode, "off" | "mtp" | "ngram" | "draft")
}

pub fn measurement_from_value(value: &Value) -> Option<Measurement> {
    let mode = value.get("mode")?.as_str()?.to_string();
    if !is_concrete(&mode) || mode == "off" {
        return None;
    }
    let without = value.get("without")?;
    let with = value.get("with")?;
    Some(Measurement {
        mode,
        code_without: without.get("code")?.as_f64()?,
        code_with: with.get("code")?.as_f64()?,
        prose_without: without.get("prose")?.as_f64()?,
        prose_with: with.get("prose")?.as_f64()?,
    })
}

pub fn refuses_for_context_shrink(context_without: Option<i64>, context_with: Option<i64>) -> bool {
    match (context_without, context_with) {
        (Some(without), Some(with)) => with < CONTEXT_FLOOR && with < without,
        _ => false,
    }
}

fn measurement_opts_in(task: Task, measurement: Option<&Measurement>) -> Option<String> {
    let measurement = measurement?;
    if !is_concrete(&measurement.mode) || measurement.mode == "off" {
        return None;
    }
    let faster = match task {
        Task::CodingEdit => measurement.code_with > measurement.code_without,
        Task::Chat => measurement.prose_with >= measurement.prose_without,
    };
    faster.then(|| measurement.mode.clone())
}

pub fn resolve(
    task: Task,
    setting: &Option<String>,
    measurement: Option<&Measurement>,
    context_without: Option<i64>,
    context_with: Option<i64>,
) -> Choice {
    if !is_auto(setting) {
        if let Some(mode) = setting.as_deref().filter(|mode| is_concrete(mode)) {
            return Choice {
                mode: mode.to_string(),
                reason: "the launch asked for this kind of speculation".into(),
            };
        }
    }

    let measured = measurement_opts_in(task, measurement);
    let (mut candidate, mut reason) = match task {
        Task::CodingEdit => (
            measured.clone().unwrap_or_else(|| "ngram".into()),
            if measured.is_some() {
                format!(
                    "a measurement showed {} faster on a code rewrite",
                    measured.as_deref().unwrap_or("ngram")
                )
            } else {
                "coding edits copy long runs of the prompt, which n-gram lookup drafts well".into()
            },
        ),
        Task::Chat => {
            if let Some(mode) = measured {
                (
                    mode.clone(),
                    format!("a measurement showed {mode} did not slow prose"),
                )
            } else {
                ("off".into(), "speculation stays off for prose chat".into())
            }
        }
    };

    if candidate != "off" && refuses_for_context_shrink(context_without, context_with) {
        candidate = "off".into();
        reason = format!(
            "speculation would shrink the fitted context from {} to {}, below {}",
            context_without.unwrap_or(0),
            context_with.unwrap_or(0),
            CONTEXT_FLOOR
        );
    }
    Choice { mode: candidate, reason }
}

/// Largest context that still fits, with `--fit`'s margin left. Zero when
/// even a tiny window does not fit, or the card's free memory is unknown.
pub fn fitted_context(input: &PlanInput, free_mib: Option<f64>) -> Option<i64> {
    let free = free_mib?;
    let trained = input.meta.context_length.unwrap_or(CONTEXT_FLOOR).max(256);
    let mut lo = 256;
    let mut hi = trained;
    let mut best = 0;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let mut trial = input.clone();
        trial.context_size = mid;
        if plan_vram(&trial, Some(free)).total_mi_b + FIT_MARGIN_MIB <= free {
            best = mid;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    Some(best)
}

/// The least context llama.cpp's `--fit` gives a chat.
const LEAST_CONTEXT: i64 = 4096;

/// A launch llama.cpp would size itself, on a computer without a GPU. When
/// memory is short its `--fit` gives up and starts every slot with 4096
/// tokens all the same, and the system ends the process. This has fewer slots
/// instead. It never refuses: the weights are read from the file and can be
/// dropped from memory, so a launch that looks too big may still run.
/// None when there is room, and llama.cpp can go on.
pub fn size_without_gpu(config: &LaunchConfig, meta: &GgufMetadata, compute: ComputeProfile, available_mib: f64) -> Option<(LaunchConfig, String)> {
    if !config.auto_fit || config.embed {
        return None;
    }
    let least = meta.context_length.filter(|n| *n > 0).unwrap_or(LEAST_CONTEXT).min(LEAST_CONTEXT);
    let mut input = PlanInput {
        meta: meta.clone(),
        gpu_layers: 999,
        context_size: least,
        cache_type_k: config.cache_type_k.clone(),
        cache_type_v: config.cache_type_v.clone(),
        ubatch: 512,
        parallel: 1,
        compute_profile: compute,
        has_gpu_backend: false,
        cpu_moe_layers: 0,
        speculative: None,
        projector_bytes: None,
    };
    // The planner counts what goes on a card, and the token embeddings stay off
    // it. Here the whole file is in the same memory.
    let left_out = (meta.file_size as f64 / (1024.0 * 1024.0) - plan_vram(&input, None).weights_mi_b).max(0.0);
    let room = available_mib - left_out;
    let wanted = config.parallel.max(1);
    let mut fits = |slots: i64| {
        input.parallel = slots;
        input.context_size = least * slots;
        plan_vram(&input, None).total_mi_b + FIT_MARGIN_MIB <= room
    };
    if fits(wanted) {
        return None;
    }
    let slots = (1..wanted).rev().find(|slots| fits(*slots)).unwrap_or(1);
    input.parallel = slots;
    let context = fitted_context(&input, Some(room)).unwrap_or(0).max(least * slots);
    let mut next = config.clone();
    next.auto_fit = false;
    next.gpu_layers = 0;
    next.parallel = slots;
    next.context_size = context;
    let note = format!(
        "No GPU, and {} MiB of memory available: starting with {context} tokens of context for {slots} chat{} at a time. Untick \"Let llama.cpp size this launch\" to choose yourself.",
        available_mib.round() as i64,
        if slots == 1 { "" } else { "s" }
    );
    Some((next, note))
}

pub fn speculation_for_mode(mode: &str, draft_meta: Option<GgufMetadata>) -> Option<Speculation> {
    match mode {
        "mtp" => Some(Speculation::Mtp),
        "ngram" => Some(Speculation::Ngram),
        "draft" => draft_meta.map(Speculation::Draft),
        _ => None,
    }
}

/// Fitted context with speculation off, and with `mode` on. `None` when the
/// card's free memory is unknown, so the guard cannot run.
pub fn fitted_pair(
    mut input: PlanInput,
    mode: &str,
    draft_meta: Option<GgufMetadata>,
    free_mib: Option<f64>,
) -> (Option<i64>, Option<i64>) {
    input.speculative = None;
    let without = fitted_context(&input, free_mib);
    input.speculative = speculation_for_mode(mode, draft_meta);
    let with = fitted_context(&input, free_mib);
    (without, with)
}

/// Resolve Auto for a launch, including the context-shrink guard when the
/// planner can estimate the fitted window.
pub fn resolve_launch(
    task: Task,
    setting: &Option<String>,
    measurement: Option<&Measurement>,
    input: Option<PlanInput>,
    draft_meta: Option<GgufMetadata>,
    free_mib: Option<f64>,
) -> Choice {
    let first = resolve(task, setting, measurement, None, None);
    if !is_auto(setting) || first.mode == "off" {
        return first;
    }
    let Some(input) = input else { return first };
    if !input.meta.embedding_length.is_some() {
        return first;
    }
    let (without, with) = fitted_pair(input, &first.mode, draft_meta, free_mib);
    resolve(task, setting, measurement, without, with)
}

pub fn measurement_for(settings: &Value, model_path: &str) -> Option<Measurement> {
    settings
        .get("speculationMeasures")
        .and_then(|all| all.get(model_path))
        .and_then(measurement_from_value)
}

/// Resolve Auto for a saved or headless launch, using the model file and the
/// last measurement of that file when they can be read.
pub fn resolve_for_config(
    config: &crate::types::LaunchConfig,
    task: Task,
    settings: &Value,
    binary: &crate::types::BinaryInfo,
) -> String {
    let measurement = measurement_for(settings, &config.model_path);
    let meta = crate::gguf::read_gguf_metadata(std::path::Path::new(&config.model_path)).ok();
    let draft_meta = config
        .draft_model_path
        .as_ref()
        .and_then(|path| crate::gguf::read_gguf_metadata(std::path::Path::new(path)).ok());
    let free = crate::probe::read_devices(binary).first().map(|d| d.free_mi_b);
    let input = meta.map(|meta| PlanInput {
        meta,
        gpu_layers: if config.auto_fit { 999 } else { config.gpu_layers },
        context_size: config.context_size,
        cache_type_k: config.cache_type_k.clone(),
        cache_type_v: config.cache_type_v.clone(),
        ubatch: 512,
        parallel: config.parallel,
        compute_profile: if binary.kind == "unified" {
            crate::vram_planner::ComputeProfile::Modern
        } else {
            crate::vram_planner::ComputeProfile::Classic
        },
        has_gpu_backend: !binary.devices.is_empty(),
        cpu_moe_layers: config.cpu_moe_layers,
        speculative: None,
        projector_bytes: None,
    });
    resolve_launch(task, &config.speculative, measurement.as_ref(), input, draft_meta, free).mode
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::GgufMetadata;
    use crate::vram_planner::{ComputeProfile, PlanInput};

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

    /// Four chats of 4096 tokens, which `--fit` starts with whatever it finds,
    /// were more than a 4 GB machine had.
    #[test]
    fn a_launch_without_a_gpu_has_fewer_slots_when_memory_is_short() {
        let meta = GgufMetadata {
            file_size: 2_497_280_256,
            block_count: Some(36),
            context_length: Some(40960),
            embedding_length: Some(2560),
            head_count: Some(32),
            head_count_kv: Some(8),
            key_length: Some(128),
            value_length: Some(128),
            ..qwen()
        };
        let config: LaunchConfig = serde_json::from_value(serde_json::json!({
            "modelPath": "/models/Qwen3-4B-Q4_K_M.gguf", "autoFit": true, "gpuLayers": 999, "contextSize": 4096,
            "flashAttn": true, "noWarmup": false, "cacheTypeK": "f16", "cacheTypeV": "f16",
            "parallel": 4, "threads": -1, "cpuMoeLayers": 0, "mmprojPath": null, "alias": null, "extraArgs": ""
        }))
        .unwrap();
        let sized = |mib: f64| size_without_gpu(&config, &meta, ComputeProfile::Modern, mib).map(|(c, _)| (c.auto_fit, c.gpu_layers, c.parallel, c.context_size));
        assert_eq!(sized(2600.0), Some((false, 0, 1, 4096)), "too little for anything, and still tried");
        let (_, _, slots, context) = sized(5000.0).expect("room for some");
        assert!((1..4).contains(&slots) && context >= slots * 4096, "{slots} slots, {context}");
        assert_eq!(sized(16000.0), None, "llama.cpp has room to choose");
        let chosen = LaunchConfig { auto_fit: false, ..config.clone() };
        assert!(size_without_gpu(&chosen, &meta, ComputeProfile::Modern, 1000.0).is_none(), "settings a person made are kept");
    }

    fn plan_input() -> PlanInput {
        PlanInput {
            meta: qwen(),
            gpu_layers: 999,
            context_size: 4096,
            cache_type_k: "f16".into(),
            cache_type_v: "f16".into(),
            ubatch: 512,
            parallel: 1,
            compute_profile: ComputeProfile::Modern,
            has_gpu_backend: true,
            cpu_moe_layers: 0,
            speculative: None,
            projector_bytes: None,
        }
    }

    #[test]
    fn coding_edit_and_prose_chat_choose_differently() {
        assert_eq!(Task::for_coding_mode("edit"), Task::CodingEdit);
        assert_eq!(Task::for_coding_mode("run"), Task::CodingEdit);
        assert_eq!(Task::for_coding_mode("inspect"), Task::Chat);
        assert_eq!(resolve(Task::CodingEdit, &None, None, None, None).mode, "ngram");
        assert_eq!(resolve(Task::Chat, &Some("auto".into()), None, None, None).mode, "off");
    }

    #[test]
    fn explicit_override_wins_over_the_task_and_the_floor() {
        assert_eq!(resolve(Task::Chat, &Some("ngram".into()), None, None, None).mode, "ngram");
        assert_eq!(resolve(Task::CodingEdit, &Some("off".into()), None, None, None).mode, "off");
        assert_eq!(
            resolve(Task::Chat, &Some("ngram".into()), None, Some(20480), Some(8192)).mode,
            "ngram"
        );
    }

    #[test]
    fn measurement_opts_chat_in_only_when_prose_did_not_slow() {
        let win = Measurement {
            mode: "ngram".into(),
            code_without: 20.0,
            code_with: 34.0,
            prose_without: 18.0,
            prose_with: 19.0,
        };
        let loss = Measurement {
            mode: "mtp".into(),
            code_without: 36.0,
            code_with: 48.0,
            prose_without: 36.0,
            prose_with: 25.0,
        };
        assert_eq!(resolve(Task::Chat, &None, Some(&win), None, None).mode, "ngram");
        assert_eq!(resolve(Task::Chat, &None, Some(&loss), None, None).mode, "off");
        assert_eq!(resolve(Task::CodingEdit, &None, Some(&loss), None, None).mode, "mtp");
    }

    #[test]
    fn auto_speculation_is_refused_when_it_would_shrink_below_the_floor() {
        let refused = resolve(Task::CodingEdit, &None, None, Some(20480), Some(8192));
        assert_eq!(refused.mode, "off");
        assert!(refused.reason.contains("shrink"));
        assert_eq!(resolve(Task::CodingEdit, &None, None, Some(32768), Some(24576)).mode, "ngram");
        assert!(refuses_for_context_shrink(Some(8192), Some(4096)));
        assert!(!refuses_for_context_shrink(Some(8192), Some(8192)));
    }

    #[test]
    fn ngram_costs_vram_and_can_shrink_the_fitted_context() {
        let input = plan_input();
        let without = fitted_context(&input, Some(1800.0)).unwrap();
        let mut with_input = input.clone();
        with_input.speculative = Some(Speculation::Ngram);
        let with = fitted_context(&with_input, Some(1800.0)).unwrap();
        assert!(without > 0);
        assert!(with <= without);
        let plan = plan_vram(&with_input, None);
        assert!((plan.speculation_mi_b - NGRAM_MIB).abs() < 0.01);
    }
}
