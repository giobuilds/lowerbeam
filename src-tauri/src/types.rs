//! Wire types shared with the renderer. Field names match `src/shared/types.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchConfig {
    pub model_path: String,
    pub auto_fit: bool,
    pub gpu_layers: i64,
    pub context_size: i64,
    pub flash_attn: bool,
    pub no_warmup: bool,
    pub cache_type_k: String,
    pub cache_type_v: String,
    pub parallel: i64,
    pub threads: i64,
    #[serde(default)]
    pub cpu_moe_layers: i64,
    pub mmproj_path: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub extra_args: String,
    #[serde(default)]
    pub speculative: Option<String>,
    #[serde(default)]
    pub draft_model_path: Option<String>,
    #[serde(default)]
    pub mmproj_offload: Option<bool>,
    #[serde(default)]
    pub embed: bool,
}

impl LaunchConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.model_path.is_empty() {
            return Err("modelPath: expected a non-empty path".into());
        }
        if !(0..=9999).contains(&self.gpu_layers) {
            return Err("gpuLayers: expected an integer from 0 to 9999".into());
        }
        if !(0..=(1 << 22)).contains(&self.context_size) {
            return Err("contextSize: expected an integer in range".into());
        }
        if !is_kv(&self.cache_type_k) || !is_kv(&self.cache_type_v) {
            return Err("cache type: expected a known KV cache type".into());
        }
        if !(1..=64).contains(&self.parallel) {
            return Err("parallel: expected an integer from 1 to 64".into());
        }
        if !(-1..=1024).contains(&self.threads) {
            return Err("threads: expected an integer from -1 to 1024".into());
        }
        if !(-1..=9999).contains(&self.cpu_moe_layers) {
            return Err("cpuMoeLayers: expected an integer from -1 to 9999".into());
        }
        if self.extra_args.len() > 4000 {
            return Err("extraArgs: too long".into());
        }
        if let Some(alias) = &self.alias {
            if alias.len() > 200 {
                return Err("alias: too long".into());
            }
        }
        if let Some(mode) = &self.speculative {
            if !matches!(mode.as_str(), "auto" | "off" | "mtp" | "ngram" | "draft") {
                return Err("speculative: expected auto, off, mtp, ngram or draft".into());
            }
        }
        Ok(())
    }
}

fn is_kv(value: &str) -> bool {
    matches!(
        value,
        "f32" | "f16" | "bf16" | "q8_0" | "q5_1" | "q5_0" | "iq4_nl" | "q4_1" | "q4_0"
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterLaunch {
    pub models: Vec<LaunchConfig>,
    pub models_max: i64,
}

impl RouterLaunch {
    pub fn validate(&self) -> Result<(), String> {
        if self.models.is_empty() || self.models.len() > 32 {
            return Err("Choose between 1 and 32 models for the router.".into());
        }
        if !(1..=32).contains(&self.models_max) {
            return Err("modelsMax: expected an integer from 1 to 32".into());
        }
        for model in &self.models {
            model.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalApiSettings {
    pub port: Option<u16>,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub lan: bool,
}

impl Default for LocalApiSettings {
    fn default() -> Self {
        Self {
            port: None,
            api_key: String::new(),
            lan: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Modalities {
    pub vision: bool,
    pub audio: bool,
    pub video: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServedModel {
    pub id: String,
    pub model_path: String,
    pub state: String,
    pub context_per_slot: Option<i64>,
    pub supports_tools: bool,
    /// The reasoning efforts it knows, or None when it does not think.
    #[serde(default)]
    pub effort_levels: Option<Vec<String>>,
    pub modalities: Option<Modalities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterStatus {
    pub models_max: i64,
    pub models: Vec<ServedModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub phase: String,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub config: Option<LaunchConfig>,
    pub load_stage: Option<String>,
    pub started_at: Option<u64>,
    pub error: Option<String>,
    pub exit_code: Option<i32>,
    pub ready_at: Option<u64>,
    pub adopted: bool,
    pub context_per_slot: Option<i64>,
    pub modalities: Option<Modalities>,
    pub supports_tools: bool,
    #[serde(default)]
    pub effort_levels: Option<Vec<String>>,
    pub api_key: Option<String>,
    pub lan: bool,
    pub router: Option<RouterStatus>,
}

impl ServerStatus {
    pub fn stopped() -> Self {
        Self {
            phase: "stopped".into(),
            pid: None,
            port: None,
            config: None,
            load_stage: None,
            started_at: None,
            error: None,
            exit_code: None,
            ready_at: None,
            adopted: false,
            context_per_slot: None,
            modalities: None,
            supports_tools: false,
            effort_levels: None,
            api_key: None,
            lan: false,
            router: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub seq: u64,
    pub ts: u64,
    pub stream: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlagDoc {
    pub names: String,
    pub argument: String,
    pub description: String,
    pub section: String,
    pub env: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuDevice {
    pub id: String,
    pub name: String,
    pub total_mi_b: f64,
    pub free_mi_b: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryInfo {
    pub path: String,
    pub kind: String,
    pub argv_prefix: Vec<String>,
    pub version: String,
    pub flags: Vec<String>,
    pub flag_docs: Vec<FlagDoc>,
    pub flash_attn_style: String,
    pub devices: Vec<GpuDevice>,
    /// The graphics are kept from it, as the processor is faster (`graphics.rs`).
    #[serde(default)]
    pub processor_only: bool,
    pub label: String,
}

impl BinaryInfo {
    pub fn missing() -> Self {
        Self {
            path: String::new(),
            kind: "unified".into(),
            argv_prefix: Vec::new(),
            version: "not found".into(),
            flags: Vec::new(),
            flag_docs: Vec::new(),
            flash_attn_style: "bare".into(),
            devices: Vec::new(),
            processor_only: false,
            label: "no llama.cpp found".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedBuild {
    pub tag: String,
    pub backend: String,
    pub path: String,
    pub digest: String,
    pub installed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinarySelection {
    pub binary: BinaryInfo,
    pub binaries: Vec<BinaryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSensor {
    pub id: String,
    pub vendor: String,
    pub vendor_id: Option<String>,
    pub device_id: Option<String>,
    pub name: Option<String>,
    pub vram_mi_b: Option<f64>,
    pub temp_c: Option<f64>,
    pub junction_c: Option<f64>,
    pub power_w: Option<f64>,
    pub power_limit_w: Option<f64>,
    #[serde(rename = "clockMHz")]
    pub clock_mhz: Option<f64>,
    #[serde(rename = "clockMaxMHz")]
    pub clock_max_mhz: Option<f64>,
    pub limit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VramPlanView {
    pub offloaded_layers: i64,
    pub total_layers: i64,
    pub weights_mi_b: f64,
    pub kv_cache_mi_b: f64,
    pub compute_mi_b: f64,
    pub backend_overhead_mi_b: f64,
    pub total_mi_b: f64,
    pub free_mi_b: Option<f64>,
    pub fits: Option<bool>,
    pub max_gpu_layers: Option<i64>,
    pub context_per_slot: i64,
    pub slots: i64,
    pub moe_blocks: Option<i64>,
    pub experts_on_cpu_mi_b: f64,
    pub notes: Vec<String>,
    pub speculation_mi_b: f64,
    pub projector_mi_b: f64,
    /// Cache types this plan was costed with, after any automatic fallback.
    #[serde(default = "default_kv")]
    pub cache_type_k: String,
    #[serde(default = "default_kv")]
    pub cache_type_v: String,
    /// True when the planner picked q8_0 because f16 would not fit.
    #[serde(default)]
    pub kv_cache_auto: bool,
}

fn default_kv() -> String {
    "f16".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    pub model_path: String,
    pub gpu_layers: i64,
    pub context_size: i64,
    pub cache_type_k: String,
    pub cache_type_v: String,
    pub parallel: i64,
    #[serde(default)]
    pub cpu_moe_layers: Option<i64>,
    #[serde(default)]
    pub speculative: Option<String>,
    #[serde(default)]
    pub draft_model_path: Option<String>,
    #[serde(default)]
    pub mmproj_path: Option<String>,
    #[serde(default)]
    pub mmproj_offload: Option<bool>,
    /// When true, the wanted context is the model's trained length.
    #[serde(default)]
    pub auto_fit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FitSuggestion {
    pub context_size: Option<i64>,
    pub gpu_layers: Option<i64>,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthStep {
    pub step: String,
    pub ok: bool,
    pub detail: String,
    pub ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckResult {
    pub binary_path: String,
    pub ok: bool,
    pub steps: Vec<HealthStep>,
    pub error: Option<String>,
    pub tokens_per_second: Option<f64>,
    pub checked_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineProfileView {
    pub gpu_bytes_per_second: Option<f64>,
    pub cpu_bytes_per_second: Option<f64>,
    pub ceiling_tokens_per_second: Option<f64>,
    pub gpu_samples: i64,
    pub cpu_samples: i64,
    pub vram_bytes: f64,
    pub ram_bytes: f64,
    pub cpu_assumed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntryView {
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nextn_layers: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokenizer_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokenizer_pre: Option<String>,
    pub mtime_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub is_projector: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copies: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projector_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlamaDownloadProgress {
    pub received: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterPlanModel {
    pub id: String,
    pub model_path: String,
    pub total_mi_b: f64,
    pub context_per_slot: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterPlanView {
    pub models: Vec<RouterPlanModel>,
    pub free_mi_b: Option<f64>,
    pub worst_case: Vec<String>,
    pub worst_case_mi_b: f64,
    pub fits: Option<bool>,
}

pub fn local_api_from_settings(settings: &Value) -> LocalApiSettings {
    settings
        .get("localApi")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}
