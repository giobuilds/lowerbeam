//! What this machine can do, learned from runs the app already performs, and
//! the generation speed that predicts for a model.
//!
//! Token generation is memory-bandwidth-bound: every token reads the weights
//! that take part in it, so throughput is roughly bytes read per token over
//! bandwidth. A mixture of experts reads only its active experts, and a model
//! too large for VRAM can keep its experts in system RAM, so the estimate
//! blends both bandwidths instead of refusing to answer.
//!
//! One measurement gives only bandwidth, assuming no per-token overhead. Two
//! or more at different sizes give both: time per token is
//! `overhead + bytes / bandwidth`, a line whose slope is the reciprocal of
//! bandwidth and whose intercept is the fixed cost that caps small models.

use crate::gguf::GgufMetadata;
use crate::vram_planner::active_parameters;
use serde_json::{json, Value};

/// Keep enough to fit a line without letting the file grow without bound.
const MAX_SAMPLES_PER_DEVICE: usize = 12;
/// Sizes within this ratio describe the same point on the line.
const SAME_SIZE_RATIO: f64 = 1.15;
/// Until a CPU-only run is measured this stands in, and the UI says so.
pub const ASSUMED_CPU_BYTES_PER_SECOND: f64 = 20e9;
/// Small models are bound by per-token overhead; about this on a small card.
pub const ASSUMED_CEILING_TOKENS_PER_SECOND: f64 = 600.0;
/// The share of the computer's memory a model can have. The system and other programs need the rest.
pub const RAM_FOR_A_MODEL: f64 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Weights read per token: for a mixture of experts, far less than the file.
    pub active_bytes: f64,
    pub seconds_per_token: f64,
    /// Whether the weights were on the GPU during the measurement.
    pub on_gpu: bool,
    pub at: f64,
}

impl Sample {
    fn from_json(value: &Value) -> Option<Self> {
        let sample = Self {
            active_bytes: value.get("activeBytes")?.as_f64()?,
            seconds_per_token: value.get("secondsPerToken")?.as_f64()?,
            on_gpu: value.get("onGpu")?.as_bool()?,
            at: value.get("at").and_then(Value::as_f64).unwrap_or(0.0),
        };
        (sample.active_bytes > 0.0 && sample.seconds_per_token > 0.0).then_some(sample)
    }

    fn to_json(self) -> Value {
        json!({ "activeBytes": self.active_bytes, "secondsPerToken": self.seconds_per_token, "onGpu": self.on_gpu, "at": self.at })
    }

    fn bytes_per_second(&self) -> f64 {
        self.active_bytes / self.seconds_per_token
    }
}

fn samples_of(calibration: Option<&Value>) -> Vec<Sample> {
    calibration
        .and_then(|c| c.get("samples"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Sample::from_json).collect())
        .unwrap_or_default()
}

/// Fold a measurement in, keeping the fastest result seen at each size. A
/// slow sample means something else was using the device, not that the
/// machine is slower.
pub fn add_sample(calibration: Option<&Value>, sample: Sample, now: f64) -> Value {
    let samples = samples_of(calibration);
    let same = |s: &Sample| {
        s.on_gpu == sample.on_gpu && s.active_bytes <= sample.active_bytes * SAME_SIZE_RATIO && s.active_bytes >= sample.active_bytes / SAME_SIZE_RATIO
    };
    let mut kept: Vec<Sample> = samples.iter().copied().filter(|s| !same(s)).collect();
    let fastest = samples
        .iter()
        .copied()
        .filter(same)
        .chain([sample])
        .reduce(|best, s| if s.seconds_per_token < best.seconds_per_token { s } else { best })
        .unwrap_or(sample);
    kept.push(fastest);
    let last = |on_gpu: bool| {
        let side: Vec<Sample> = kept.iter().copied().filter(|s| s.on_gpu == on_gpu).collect();
        side[side.len().saturating_sub(MAX_SAMPLES_PER_DEVICE)..].to_vec()
    };
    let all: Vec<Value> = last(true).into_iter().chain(last(false)).map(Sample::to_json).collect();
    json!({ "samples": all, "updatedAt": now })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Derived {
    pub gpu_bytes_per_second: Option<f64>,
    pub cpu_bytes_per_second: Option<f64>,
    /// Throughput small models converge on, where overhead rather than size rules.
    pub ceiling_tokens_per_second: Option<f64>,
    pub gpu_samples: usize,
    pub cpu_samples: usize,
}

pub fn derive(calibration: Option<&Value>) -> Derived {
    let samples = samples_of(calibration);
    let gpu: Vec<Sample> = samples.iter().copied().filter(|s| s.on_gpu).collect();
    let cpu: Vec<Sample> = samples.iter().copied().filter(|s| !s.on_gpu).collect();
    let (gpu_bw, ceiling) = fit(&gpu);
    let (cpu_bw, _) = fit(&cpu);
    Derived {
        gpu_bytes_per_second: gpu_bw,
        cpu_bytes_per_second: cpu_bw,
        ceiling_tokens_per_second: ceiling,
        gpu_samples: gpu.len(),
        cpu_samples: cpu.len(),
    }
}

/// Least squares over `t = overhead + bytes / bandwidth`. With one sample,
/// or sizes too close to separate, overhead is taken as zero: that
/// understates bandwidth slightly rather than inventing an overhead.
fn fit(samples: &[Sample]) -> (Option<f64>, Option<f64>) {
    let best = || samples.iter().map(Sample::bytes_per_second).fold(None, |best: Option<f64>, bw| Some(best.map_or(bw, |b| b.max(bw))));
    match samples.len() {
        0 => return (None, None),
        1 => return (best(), None),
        _ => {}
    }
    let n = samples.len() as f64;
    let sum_x: f64 = samples.iter().map(|s| s.active_bytes).sum();
    let sum_y: f64 = samples.iter().map(|s| s.seconds_per_token).sum();
    let sum_xy: f64 = samples.iter().map(|s| s.active_bytes * s.seconds_per_token).sum();
    let sum_xx: f64 = samples.iter().map(|s| s.active_bytes * s.active_bytes).sum();
    let denominator = n * sum_xx - sum_x * sum_x;
    if denominator <= 0.0 || !denominator.is_finite() {
        return (best(), None);
    }
    let slope = (n * sum_xy - sum_x * sum_y) / denominator;
    let intercept = (sum_y - slope * sum_x) / n;
    // Bigger models running faster means noise, not a trend.
    if slope <= 0.0 {
        return (best(), None);
    }
    // Two large models alone once implied a 1906 tok/s ceiling where small
    // ones showed about 630, so a ceiling needs three samples over a wide span.
    let largest = samples.iter().map(|s| s.active_bytes).fold(0.0, f64::max);
    let smallest = samples.iter().map(|s| s.active_bytes).fold(f64::INFINITY, f64::min);
    let trustworthy = samples.len() >= 3 && largest / smallest >= 5.0;
    (Some(1.0 / slope), (trustworthy && intercept > 0.0).then(|| 1.0 / intercept))
}

/// This machine, as a speed estimate needs it. None until a run measured it:
/// no speed is invented from a specification sheet.
#[derive(Clone, Copy, Debug)]
pub struct MachineProfile {
    pub gpu_bytes_per_second: Option<f64>,
    pub cpu_bytes_per_second: f64,
    /// Free VRAM, or 0 with no usable GPU.
    pub vram_bytes: f64,
    /// System RAM the model may use.
    pub ram_bytes: f64,
    pub ceiling_tokens_per_second: f64,
}

impl MachineProfile {
    pub fn from_calibration(calibration: Option<&Value>, free_vram_mib: f64, total_ram_bytes: f64) -> Option<Self> {
        let derived = derive(calibration);
        if derived.gpu_bytes_per_second.is_none() && derived.cpu_bytes_per_second.is_none() {
            return None;
        }
        Some(Self {
            gpu_bytes_per_second: derived.gpu_bytes_per_second,
            cpu_bytes_per_second: derived.cpu_bytes_per_second.unwrap_or(ASSUMED_CPU_BYTES_PER_SECOND),
            vram_bytes: free_vram_mib * 1024.0 * 1024.0,
            ram_bytes: total_ram_bytes * RAM_FOR_A_MODEL,
            ceiling_tokens_per_second: derived.ceiling_tokens_per_second.unwrap_or(ASSUMED_CEILING_TOKENS_PER_SECOND),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeedEstimate {
    pub tokens_per_second: Option<f64>,
    /// `gpu`, `hybrid-moe`, `partial`, `cpu` or `wont-load`.
    pub placement: &'static str,
    pub moe: bool,
    /// Plain-language reasons, shown so the number can be judged.
    pub notes: Vec<String>,
}

/// The weights read per token for a model file, which is what a measured
/// speed is a sample of.
pub fn active_bytes(meta: &GgufMetadata, file_bytes: f64) -> Option<f64> {
    let params = active_parameters(meta)?;
    Some(file_bytes * params.active / params.total)
}

/// Where the weights would have to live. No speed is needed to say it.
pub fn placement_of(moe: bool, file_bytes: f64, has_gpu: bool, vram_bytes: f64, ram_bytes: f64) -> &'static str {
    if file_bytes <= vram_bytes && has_gpu {
        "gpu"
    } else if file_bytes > vram_bytes + ram_bytes {
        "wont-load"
    } else if !has_gpu {
        "cpu"
    } else if moe {
        "hybrid-moe"
    } else {
        "partial"
    }
}

pub fn estimate_speed(meta: &GgufMetadata, machine: &MachineProfile, file_bytes: f64) -> SpeedEstimate {
    let Some(params) = active_parameters(meta) else {
        return SpeedEstimate { tokens_per_second: None, placement: "gpu", moe: false, notes: vec!["The model header did not describe its shape.".into()] };
    };
    let mut notes = Vec::new();
    let active_fraction = params.active / params.total;
    let active_bytes = file_bytes * active_fraction;
    let expert_share = if params.moe && params.active > 0.0 { params.active_expert / params.active } else { 0.0 };
    if params.moe {
        notes.push(format!(
            "{} of {} experts run per token, so it reads about {:.0}% of its weights each time",
            meta.expert_used_count.unwrap_or(0),
            meta.expert_count.unwrap_or(0),
            active_fraction * 100.0
        ));
    }
    let gpu = machine.gpu_bytes_per_second.filter(|_| machine.vram_bytes > 0.0);
    let placement = placement_of(params.moe, file_bytes, gpu.is_some(), machine.vram_bytes, machine.ram_bytes);
    let cpu = machine.cpu_bytes_per_second;
    let seconds = match (placement, gpu) {
        ("wont-load", _) => {
            notes.push("Larger than VRAM and system RAM together.".into());
            return SpeedEstimate { tokens_per_second: None, placement, moe: params.moe, notes };
        }
        ("gpu", Some(gpu)) => {
            notes.push("Fits entirely in VRAM.".into());
            active_bytes / gpu
        }
        ("hybrid-moe", Some(gpu)) => {
            let expert_bytes = active_bytes * expert_share;
            notes.push("Too large for VRAM, but the experts can sit in system RAM with attention on the GPU (--cpu-moe), which is far better than splitting layers.".into());
            (active_bytes - expert_bytes) / gpu + expert_bytes / cpu
        }
        ("partial", Some(gpu)) => {
            let on_gpu = (machine.vram_bytes / file_bytes).min(1.0);
            notes.push(format!(
                "Only about {:.0}% fits in VRAM; the rest is read from system RAM every token, which dominates the time.",
                on_gpu * 100.0
            ));
            active_bytes * on_gpu / gpu + active_bytes * (1.0 - on_gpu) / cpu
        }
        _ => {
            notes.push("Runs on the CPU.".into());
            active_bytes / cpu
        }
    };
    let raw = 1.0 / seconds;
    let tokens_per_second = raw.min(machine.ceiling_tokens_per_second);
    if tokens_per_second < raw {
        notes.push("Small enough that per-token overhead, not bandwidth, sets the pace.".into());
    }
    SpeedEstimate { tokens_per_second: Some(tokens_per_second), placement, moe: params.moe, notes }
}

/// Reading pace is around 5 to 10 tokens a second: above it a reply keeps up
/// with a person, below it waiting becomes the experience.
pub fn comfort_of(tokens_per_second: Option<f64>) -> &'static str {
    match tokens_per_second {
        None => "unknown",
        Some(t) if t >= 40.0 => "fast",
        Some(t) if t >= 15.0 => "comfortable",
        Some(t) if t >= 5.0 => "slow",
        Some(_) => "painful",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: f64 = 1e9;

    fn sample(gb: f64, tok_per_sec: f64, on_gpu: bool) -> Sample {
        Sample { active_bytes: gb * GB, seconds_per_token: 1.0 / tok_per_sec, on_gpu, at: 0.0 }
    }

    fn calibration(samples: &[Sample]) -> Value {
        samples.iter().fold(json!({ "samples": [], "updatedAt": 0 }), |c, s| add_sample(Some(&c), *s, 1.0))
    }

    #[test]
    fn the_fastest_sample_at_a_size_is_kept_and_sizes_are_kept_apart() {
        let c = calibration(&[sample(5.0, 30.0, true), sample(5.2, 34.0, true), sample(5.1, 20.0, true), sample(5.0, 10.0, false)]);
        let samples = samples_of(Some(&c));
        assert_eq!(samples.len(), 2, "one per device at this size: {samples:?}");
        assert!((samples[0].seconds_per_token - 1.0 / 34.0).abs() < 1e-12);
        assert!(!samples[1].on_gpu);
        let many = calibration(&(0..20).map(|i| sample(1.0 + i as f64, 10.0, true)).collect::<Vec<_>>());
        assert_eq!(samples_of(Some(&many)).len(), MAX_SAMPLES_PER_DEVICE);
    }

    #[test]
    fn a_line_through_three_wide_samples_gives_bandwidth_and_a_ceiling() {
        // t = 1/600 + bytes / 170 GB/s
        let at = |gb: f64| 1.0 / (1.0 / 600.0 + gb * GB / (170.0 * GB));
        let c = calibration(&[sample(0.5, at(0.5), true), sample(2.0, at(2.0), true), sample(6.0, at(6.0), true)]);
        let d = derive(Some(&c));
        assert!((d.gpu_bytes_per_second.unwrap() / GB - 170.0).abs() < 0.5, "{d:?}");
        assert!((d.ceiling_tokens_per_second.unwrap() - 600.0).abs() < 1.0, "{d:?}");
        assert_eq!((d.gpu_samples, d.cpu_samples), (3, 0));
    }

    #[test]
    fn two_close_samples_claim_no_ceiling_and_one_sample_is_plain_bandwidth() {
        let d = derive(Some(&calibration(&[sample(4.0, 40.0, true), sample(5.0, 31.0, true)])));
        assert!(d.gpu_bytes_per_second.is_some() && d.ceiling_tokens_per_second.is_none(), "{d:?}");
        let one = derive(Some(&calibration(&[sample(4.0, 40.0, true)])));
        assert!((one.gpu_bytes_per_second.unwrap() / GB - 160.0).abs() < 1e-9);
        assert_eq!(derive(None), Derived::default());
    }

    fn dense() -> GgufMetadata {
        GgufMetadata {
            block_count: Some(32),
            embedding_length: Some(4096),
            head_count: Some(32),
            head_count_kv: Some(8),
            feed_forward_length: Some(14336),
            vocab_size: Some(128_000),
            ..Default::default()
        }
    }

    fn moe() -> GgufMetadata {
        GgufMetadata {
            block_count: Some(48),
            embedding_length: Some(2048),
            head_count: Some(32),
            head_count_kv: Some(4),
            expert_count: Some(128),
            expert_used_count: Some(8),
            expert_feed_forward_length: Some(768),
            vocab_size: Some(150_000),
            ..Default::default()
        }
    }

    fn machine(vram_gb: f64) -> MachineProfile {
        MachineProfile {
            gpu_bytes_per_second: Some(170.0 * GB),
            cpu_bytes_per_second: 20.0 * GB,
            vram_bytes: vram_gb * GB,
            ram_bytes: 20.0 * GB,
            ceiling_tokens_per_second: 600.0,
        }
    }

    #[test]
    fn placement_follows_where_the_weights_can_live() {
        let fits = estimate_speed(&dense(), &machine(8.0), 4.9 * GB);
        assert_eq!(fits.placement, "gpu");
        assert!((fits.tokens_per_second.unwrap() - 170.0 / 4.9).abs() < 0.5, "{fits:?}");
        let partial = estimate_speed(&dense(), &machine(8.0), 16.0 * GB);
        assert_eq!(partial.placement, "partial");
        assert!(partial.tokens_per_second.unwrap() < fits.tokens_per_second.unwrap() / 2.0);
        let hybrid = estimate_speed(&moe(), &machine(8.0), 17.0 * GB);
        assert_eq!(hybrid.placement, "hybrid-moe");
        assert!(hybrid.tokens_per_second.unwrap() > partial.tokens_per_second.unwrap(), "a sparse MoE beats a split dense model");
        assert!(hybrid.notes[0].contains("8 of 128 experts"), "{:?}", hybrid.notes);
        let huge = estimate_speed(&dense(), &machine(8.0), 40.0 * GB);
        assert_eq!((huge.placement, huge.tokens_per_second), ("wont-load", None));
        let tiny = estimate_speed(&dense(), &machine(8.0), 0.1 * GB);
        assert_eq!(tiny.tokens_per_second, Some(600.0));
    }

    #[test]
    fn no_measurement_no_profile_and_comfort_bands() {
        assert!(MachineProfile::from_calibration(None, 8000.0, 32.0 * GB).is_none());
        let only_gpu = MachineProfile::from_calibration(Some(&calibration(&[sample(4.0, 40.0, true)])), 8000.0, 32.0 * GB).unwrap();
        assert_eq!(only_gpu.cpu_bytes_per_second, ASSUMED_CPU_BYTES_PER_SECOND);
        assert_eq!(comfort_of(None), "unknown");
        assert_eq!(comfort_of(Some(50.0)), "fast");
        assert_eq!(comfort_of(Some(20.0)), "comfortable");
        assert_eq!(comfort_of(Some(6.0)), "slow");
        assert_eq!(comfort_of(Some(2.0)), "painful");
    }
}
