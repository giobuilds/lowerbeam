//! Integrated graphics or the processor: which of them runs a model faster.
//!
//! A graphics card of its own is faster than the processor, and is always used.
//! Graphics that are part of the processor share its memory, and there it
//! depends on the computer. So where they are all there is, a short test runs
//! the person's own model once on each, and llama.cpp then gets the faster one.
//! One build serves both: it uses the processor when it is shown no graphics.
//!
//! What was found is kept in settings with the graphics it was found for. With
//! a card added later, it no longer holds.

use crate::bench::{bench_program, run_one, BenchRequest, BenchResult};
use crate::process::{kill_group, SIGTERM};
use crate::settings::SettingsStore;
use crate::types::{BinaryInfo, GpuDevice};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// llama.cpp's own setting for the Vulkan devices it may use. Empty, it is none.
const VISIBLE: &str = "GGML_VK_VISIBLE_DEVICES";

/// What the test runs. Short, as someone waits for it, and long enough for the
/// graphics' programs to have been compiled, which llama.cpp's warm-up does.
const PROMPT: u32 = 128;
const GENERATED: u32 = 32;
/// A side that takes longer than this has lost.
const LIMIT: Duration = Duration::from_secs(150);

/// The reply the two are compared by: a question of some length, and its answer.
const REPLY: (f64, f64) = (512.0, 256.0);
/// The processor has to be this much faster. Otherwise it is better left free
/// for everything else the computer does.
const MARGIN: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    Graphics,
    Processor,
}

/// Tokens a second, reading a prompt and writing an answer.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Speed {
    pub prompt: f64,
    pub generation: f64,
}

impl Speed {
    fn of(results: &[BenchResult]) -> Option<Self> {
        let rate = |kind: &str| results.iter().find(|row| row.kind == kind).map(|row| row.tokens_per_second).filter(|n| n.is_finite() && *n > 0.0);
        Some(Self { prompt: rate("prompt")?, generation: rate("generation")? })
    }

    fn reply_seconds(&self) -> f64 {
        REPLY.0 / self.prompt + REPLY.1 / self.generation
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Test {
    /// The model file, by name, and the llama.cpp it ran in.
    pub model: String,
    pub llama: String,
    /// None for the one that could not run it, or took too long.
    pub graphics: Option<Speed>,
    pub processor: Option<Speed>,
    pub at: u64,
}

/// `graphics` in settings.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    #[serde(rename = "use")]
    pub uses: Use,
    /// The graphics it is about, by name.
    pub devices: Vec<String>,
    pub test: Option<Test>,
}

/// What the window shows of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub devices: Vec<Device>,
    /// There are graphics, and all of them are part of the processor.
    pub shared: bool,
    pub uses: Use,
    pub test: Option<Test>,
    pub testing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub name: String,
    /// Part of the processor. None where llama.cpp does not say.
    pub integrated: Option<bool>,
}

/// `graphics` as it is kept. One that cannot be read is as good as none: the
/// test can be done again, and the other settings must not be lost with it.
pub fn normalize(value: Option<&Value>) -> Value {
    value.and_then(|value| serde_json::from_value::<Choice>(value.clone()).ok()).map_or(Value::Null, |choice| json!(choice))
}

fn names(devices: &[GpuDevice]) -> Vec<String> {
    devices.iter().map(|device| device.name.clone()).collect()
}

/// What was chosen for the graphics this llama.cpp finds.
fn choice_for(found: &BinaryInfo, settings: &Value) -> Option<Choice> {
    let choice: Choice = serde_json::from_value(settings.get("graphics")?.clone()).ok()?;
    (!found.devices.is_empty() && choice.devices == names(&found.devices)).then_some(choice)
}

/// A llama.cpp as the app uses it: without graphics where the processor was
/// chosen over them. It then counts as one that has none everywhere else.
pub fn as_chosen(mut found: BinaryInfo, settings: &Value) -> BinaryInfo {
    found.processor_only = choice_for(&found, settings).is_some_and(|choice| choice.uses == Use::Processor);
    if found.processor_only {
        found.devices.clear();
    }
    found
}

/// Starts describing a program of this llama.cpp, which every one of them has
/// to: it is what keeps the graphics from it.
pub fn command(binary: &BinaryInfo, program: impl AsRef<OsStr>) -> Command {
    let mut cmd = crate::process::command(program);
    if binary.processor_only {
        cmd.env(VISIBLE, "");
    }
    cmd
}

/// Which of llama.cpp's Vulkan devices are part of the processor, by number:
/// `ggml_vulkan: 0 = Intel(R) UHD Graphics 620 (Intel) | uma: 1 | fp16: 1 | …`
fn parse_shared(text: &str) -> Vec<(usize, bool)> {
    text.lines()
        .filter_map(|line| {
            let (number, rest) = line.trim().strip_prefix("ggml_vulkan:")?.split_once('=')?;
            let shares = rest.split('|').find_map(|part| part.trim().strip_prefix("uma:"))?;
            Some((number.trim().parse().ok()?, shares.trim() == "1"))
        })
        .collect()
}

fn with_shared(devices: &[GpuDevice], shared: &[(usize, bool)]) -> Vec<Device> {
    let of = |id: &str| {
        let number: usize = id.strip_prefix("Vulkan")?.parse().ok()?;
        shared.iter().find(|(n, _)| *n == number).map(|(_, is)| *is)
    };
    devices.iter().map(|device| Device { name: device.name.clone(), integrated: of(&device.id) }).collect()
}

/// The graphics llama.cpp finds, and which are part of the processor. Only its
/// benchmark says the second: the server lists the same devices without it.
fn devices_of(found: &BinaryInfo) -> Vec<Device> {
    if found.devices.is_empty() {
        return Vec::new();
    }
    let said = bench_program(found)
        .and_then(|(program, mut args)| {
            args.push("--list-devices".into());
            crate::probe::capture(&program.to_string_lossy(), &args)
        })
        .unwrap_or_default();
    with_shared(&found.devices, &parse_shared(&said))
}

pub fn view(found: &BinaryInfo, settings: &Value, testing: bool) -> View {
    let devices = devices_of(found);
    let choice = choice_for(found, settings);
    View {
        shared: !devices.is_empty() && devices.iter().all(|device| device.integrated == Some(true)),
        devices,
        uses: choice.as_ref().map_or(Use::Graphics, |choice| choice.uses),
        test: choice.and_then(|choice| choice.test),
        testing,
    }
}

fn faster(graphics: Option<Speed>, processor: Option<Speed>) -> Option<Use> {
    match (graphics, processor) {
        (None, None) => None,
        (Some(_), None) => Some(Use::Graphics),
        (None, Some(_)) => Some(Use::Processor),
        (Some(graphics), Some(processor)) if processor.reply_seconds() < graphics.reply_seconds() * MARGIN => Some(Use::Processor),
        _ => Some(Use::Graphics),
    }
}

pub fn choose(found: &BinaryInfo, settings: &SettingsStore, uses: Use, test: Option<Test>) -> Result<(), String> {
    if found.devices.is_empty() {
        return Err("llama.cpp finds no graphics here, so it runs on the processor.".into());
    }
    let test = test.or_else(|| choice_for(found, &settings.current()).and_then(|choice| choice.test));
    settings.patch(&json!({ "graphics": Choice { uses, devices: names(&found.devices), test } })).map(|_| ())
}

/// The test, of which one runs at a time.
pub struct Tester {
    running: AtomicBool,
    cancelled: AtomicBool,
    child: Mutex<Option<u32>>,
}

struct Turn<'a>(&'a AtomicBool);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Tester {
    pub fn new() -> Self {
        Self { running: AtomicBool::new(false), cancelled: AtomicBool::new(false), child: Mutex::new(None) }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.end();
    }

    fn end(&self) {
        if let Some(pid) = *self.child.lock().unwrap_or_else(|e| e.into_inner()) {
            kill_group(pid, SIGTERM);
        }
    }

    /// Runs the model on each, and says which is faster. `step` is told whose
    /// turn it is.
    pub fn run(&self, found: &BinaryInfo, model_path: &str, step: &dyn Fn(Use)) -> Result<(Use, Test), String> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err("The graphics are being tested already.".into());
        }
        let _turn = Turn(&self.running);
        self.cancelled.store(false, Ordering::SeqCst);
        let mut failed = Vec::new();
        let mut speeds = [None, None];
        for (slot, uses) in speeds.iter_mut().zip([Use::Graphics, Use::Processor]) {
            step(uses);
            match self.speed(found, model_path, uses) {
                _ if self.cancelled.load(Ordering::SeqCst) => return Err("The test was cancelled.".into()),
                Ok(speed) => *slot = Some(speed),
                Err(why) => failed.push(why),
            }
        }
        let [graphics, processor] = speeds;
        let uses = faster(graphics, processor).ok_or_else(|| format!("This model runs on neither: {}", failed.join(" ")))?;
        let model = std::path::Path::new(model_path).file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        Ok((uses, Test { model, llama: found.version.clone(), graphics, processor, at: crate::logs::now_ms() }))
    }

    fn speed(&self, found: &BinaryInfo, model_path: &str, uses: Use) -> Result<Speed, String> {
        let request = BenchRequest {
            model_path: model_path.into(),
            n_prompt: PROMPT,
            n_gen: GENERATED,
            repetitions: 1,
            gpu_layers: vec![if uses == Use::Graphics { 999 } else { 0 }],
            threads: vec![],
            cache_types: vec![],
            flash_attn: vec![],
            ubatch: vec![],
        };
        let binary = BinaryInfo { processor_only: uses == Use::Processor, ..found.clone() };
        let (program, args) = crate::bench::bench_command(&binary, &request)?;
        let mut cmd = command(&binary, program);
        cmd.args(args);
        let done = AtomicBool::new(false);
        let (ran, late) = std::thread::scope(|threads| {
            let clock = threads.spawn(|| {
                let started = Instant::now();
                while !done.load(Ordering::SeqCst) && started.elapsed() < LIMIT {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let late = !done.load(Ordering::SeqCst);
                if late {
                    self.end();
                }
                late
            });
            let ran = run_one(cmd, 0, &self.child, &self.cancelled, &|_, _, _| {});
            done.store(true, Ordering::SeqCst);
            (ran, clock.join().unwrap_or(false))
        });
        if late {
            return Err("It took too long.".into());
        }
        Speed::of(&ran?.0).ok_or_else(|| "llama.cpp measured nothing.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// What llama.cpp b13368 prints, and the same line for graphics in the processor.
    const CARD: &str = "ggml_vulkan: Found 1 Vulkan devices:\r\nggml_vulkan: 0 = NVIDIA GeForce GT 1030 (NVIDIA) | uma: 0 | rebar: 0 | fp16: 0 | matrix cores: none\r\n";
    const INSIDE: &str = "ggml_vulkan: 0 = Intel(R) UHD Graphics 620 (KBL GT2) (Intel open-source Mesa driver) | uma: 1 | rebar: 0 | fp16: 1 | matrix cores: none\n";

    fn device(id: &str, name: &str) -> GpuDevice {
        GpuDevice { id: id.into(), name: name.into(), total_mi_b: 4000.0, free_mi_b: 3000.0 }
    }

    fn found(devices: Vec<GpuDevice>) -> BinaryInfo {
        BinaryInfo { path: "/opt/llama".into(), kind: "unified".into(), devices, ..BinaryInfo::missing() }
    }

    fn store(label: &str) -> (SettingsStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lowerbeam-graphics-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (SettingsStore::open(dir.join("settings.json")), dir)
    }

    #[test]
    fn llama_cpp_says_which_graphics_are_part_of_the_processor() {
        assert_eq!(parse_shared(CARD), vec![(0, false)]);
        assert_eq!(parse_shared(INSIDE), vec![(0, true)]);
        let shown = with_shared(&[device("Vulkan0", "Intel"), device("ROCm0", "AMD")], &parse_shared(INSIDE));
        assert_eq!(shown.iter().map(|d| d.integrated).collect::<Vec<_>>(), vec![Some(true), None], "one it says nothing about stays unknown");
    }

    #[test]
    fn the_processor_has_to_be_clearly_faster_for_a_whole_reply() {
        let speed = |prompt, generation| Some(Speed { prompt, generation });
        assert_eq!(faster(speed(100.0, 5.0), speed(30.0, 10.0)), Some(Use::Processor), "slower to read, much faster to write");
        assert_eq!(faster(speed(200.0, 8.0), speed(20.0, 9.0)), Some(Use::Graphics), "faster to write, but the wait before it is longer");
        assert_eq!(faster(speed(100.0, 10.0), speed(100.0, 10.5)), Some(Use::Graphics), "as good as equal");
        assert_eq!(faster(None, speed(1.0, 1.0)), Some(Use::Processor));
        assert_eq!(faster(speed(1.0, 1.0), None), Some(Use::Graphics));
        assert_eq!(faster(None, None), None);
    }

    #[test]
    fn a_choice_holds_for_the_graphics_it_was_made_for() {
        let (settings, dir) = store("choice");
        let inside = found(vec![device("Vulkan0", "Intel")]);
        assert!(!as_chosen(inside.clone(), &settings.current()).processor_only);

        choose(&inside, &settings, Use::Processor, None).unwrap();
        let reopened = SettingsStore::open(dir.join("settings.json")).current();
        let used = as_chosen(inside.clone(), &reopened);
        assert!(used.processor_only && used.devices.is_empty());
        assert_eq!(command(&used, "llama").get_envs().find(|(name, _)| *name == VISIBLE).unwrap().1, Some(OsStr::new("")));

        let card = as_chosen(found(vec![device("Vulkan0", "A new card")]), &reopened);
        assert!(!card.processor_only && card.devices.len() == 1);
        assert!(command(&card, "llama").get_envs().all(|(name, _)| name != VISIBLE));

        choose(&inside, &settings, Use::Graphics, None).unwrap();
        assert!(!as_chosen(inside, &settings.current()).processor_only);
        assert!(choose(&found(vec![]), &settings, Use::Processor, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_that_cannot_be_read_is_dropped_and_the_rest_kept() {
        assert_eq!(normalize(Some(&json!({ "use": "both" }))), Value::Null);
        assert_eq!(normalize(None), Value::Null);
        let kept = json!({ "use": "processor", "devices": ["Intel"], "test": null });
        assert_eq!(normalize(Some(&kept)), kept);
    }

    /// A stand-in that is slow with graphics and fast when it is shown none.
    #[test]
    fn the_test_runs_the_model_on_both_and_picks_the_faster() {
        let (settings, dir) = store("test");
        let rows = |prompt: f64, generation: f64| format!(r#"[{{"n_prompt":128,"n_gen":0,"avg_ts":{prompt:.1}}},{{"n_prompt":0,"n_gen":32,"avg_ts":{generation:.1}}}]"#);
        let fake = crate::platform::testing::script(
            &dir.join("llama"),
            &format!("if [ -n \"${{{VISIBLE}+set}}\" ]; then echo '{}'; else echo '{}'; fi", rows(40.0, 12.0), rows(30.0, 4.0)),
            // cmd cannot tell an empty variable from one that is not set, so this goes by what it is asked for.
            &format!("echo %*| findstr /c:\"-ngl 0\" >nul && (echo {}) || (echo {})", rows(40.0, 12.0), rows(30.0, 4.0)),
        );
        let binary = BinaryInfo { path: fake.to_string_lossy().into_owned(), version: "0 (build 1)".into(), ..found(vec![device("Vulkan0", "Intel")]) };
        let steps = Mutex::new(Vec::new());
        let (uses, test) = Tester::new().run(&binary, "/m/model.gguf", &|step| steps.lock().unwrap().push(step)).unwrap();
        assert_eq!(uses, Use::Processor);
        assert_eq!(*steps.lock().unwrap(), vec![Use::Graphics, Use::Processor]);
        assert_eq!((test.graphics.unwrap().generation, test.processor.unwrap().generation, test.model.as_str()), (4.0, 12.0, "model.gguf"));

        choose(&binary, &settings, uses, Some(test.clone())).unwrap();
        choose(&binary, &settings, Use::Graphics, None).unwrap();
        assert_eq!(choice_for(&binary, &settings.current()).unwrap().test, Some(test), "choosing by hand keeps what was measured");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_model_that_runs_on_neither_says_why() {
        let (_, dir) = store("neither");
        let fake = crate::platform::testing::script(&dir.join("llama"), "echo 'failed to load model' >&2\nexit 1", "echo failed to load model>&2\nexit /b 1");
        let binary = BinaryInfo { path: fake.to_string_lossy().into_owned(), ..found(vec![device("Vulkan0", "Intel")]) };
        let why = Tester::new().run(&binary, "/m/model.gguf", &|_| {}).unwrap_err();
        assert!(why.contains("neither") && why.contains("failed to load model"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
