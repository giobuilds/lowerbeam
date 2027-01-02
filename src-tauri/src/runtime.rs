//! Process-wide Phase 3 state: supervisor, discovered binaries, model cache, downloads.

use crate::fit::fit_params;
use crate::gguf::read_gguf_metadata;
use crate::gpu::read_host_gpu_sensors;
use crate::health::run_health_check;
use crate::llama_manage::{
    delete_managed_dir, forget_managed_build, llama_root, managed_directory, managed_from_settings,
    remember_managed_build, removal_blocked,
};
use crate::llama_release::ReleaseClient;
use crate::memory::total_ram_bytes;
use crate::chat_stream::StreamHub;
use crate::conversations::{conversations_dir, ConversationStore};
use crate::hf::{download_dir, history_from_settings, DownloadManager, HfClient, Room};
use crate::library::{remove_model_and_projector, RemovableModel};
use crate::models::{library_roots, meta_from_view, scan_models};
use crate::network::NetworkGate;
use crate::probe::{missing_binary, probe_binary, read_devices, Candidate};
use crate::settings::SettingsStore;
use crate::supervisor::Supervisor;
use crate::types::{
    local_api_from_settings, BinaryInfo, BinarySelection, FitSuggestion, LaunchConfig, MachineProfileView, ModelEntryView,
    PlanRequest, RouterLaunch, RouterPlanModel, RouterPlanView, ServerStatus,
};
use crate::vram_planner::{
    apply_kv_fallback, choose_kv_cache, kv_fallback_note, plan_vram, router_worst_case, wanted_context, ComputeProfile,
    PlanInput, Speculation,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Save the MCP server list through the app's settings store. Writing the
/// file beside it would leave the store's cache without the change, and the
/// next unrelated save would write the old list back.
pub fn persist_mcp_servers(settings: &SettingsStore, configs: &[crate::mcp::McpServerConfig]) {
    let _ = settings.patch(&json!({ "mcpServers": configs }));
}

/// Holds a "one at a time" flag, and lets go of it however the work ends:
/// returned, failed or unwound. A flag left set would refuse every later try
/// until the app was restarted.
struct Running<'a>(&'a AtomicBool);

impl<'a> Running<'a> {
    fn claim(flag: &'a AtomicBool) -> Option<Self> {
        (!flag.swap(true, Ordering::SeqCst)).then_some(Self(flag))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub struct Runtime {
    pub supervisor: Supervisor,
    pub start_last: Arc<crate::start_last::StartLast>,
    pub discovered: Mutex<Vec<BinaryInfo>>,
    pub models: Mutex<Option<Vec<ModelEntryView>>>,
    pub fit_cache: Mutex<HashMap<String, Option<FitSuggestion>>>,
    /// What `room` found last, when, and for what.
    room: Mutex<Option<(Instant, (String, bool, bool), Option<Room>)>>,
    pub data_dir: PathBuf,
    pub offline: Arc<AtomicBool>,
    pub download_cancel: Arc<AtomicBool>,
    pub download_running: AtomicBool,
    pub conversations: ConversationStore,
    pub downloads: Arc<DownloadManager>,
    pub streams: StreamHub,
    pub mcp: Arc<crate::mcp::McpRegistry>,
    pub coding: Arc<crate::coding::CodingSupervisor>,
    pub updater: Arc<crate::updater::Updater>,
    pub slots: crate::slots::SlotCache,
    pub bench: crate::bench::BenchRunner,
    pub graphics: crate::graphics::Tester,
    pub dictation: Arc<crate::dictation::Dictation>,
    pub documents: Arc<crate::documents::Documents>,
    /// Chat or coding-edit: Auto speculation follows this until the next task.
    pub speculation_task: Mutex<crate::speculation::Task>,
}

impl Runtime {
    pub fn boot(
        data_dir: PathBuf,
        settings: Arc<SettingsStore>,
        app: AppHandle,
        network: &Arc<NetworkGate>,
        profiles: Arc<crate::profiles::ProfileStore>,
    ) -> Self {
        let current = settings.current();
        let (discovered, chosen) = crate::llama_manage::choose_binary(&current);
        let app_status = app.clone();
        let app_log = app.clone();
        // A launch is worth keeping once it reaches ready, not before.
        let recorder = crate::recorder::Recorder::new(profiles);
        let start_last = Arc::new(crate::start_last::StartLast::new(settings.clone()));
        let loads = start_last.clone();
        let supervisor = Supervisor::new(
            chosen,
            data_dir.join("server.json"),
            Arc::new(move |status| {
                recorder.observe(&status);
                loads.observe(&status.phase);
                let _ = app_status.emit("server:status", &status);
            }),
            Arc::new(move || {
                let _ = app_log.emit("logs:changed", ());
            }),
        );
        supervisor.adopt_or_reap();
        let offline = Arc::new(AtomicBool::new(network.is_offline()));
        let conversations = ConversationStore::open(conversations_dir(&data_dir)).unwrap_or_else(|err| {
            eprintln!("could not open the conversation folder: {err}");
            ConversationStore::open(std::env::temp_dir().join("lowerbeam-conversations")).expect("conversation folder")
        });
        let downloads = Arc::new(DownloadManager::new(
            download_dir(&settings),
            HfClient::production(offline.clone()),
            history_from_settings(&settings),
            Some(settings.clone()),
        ));
        let persist_settings = settings.clone();
        let mcp = Arc::new(crate::mcp::McpRegistry::new(move |configs| persist_mcp_servers(&persist_settings, configs)).keeping_in(data_dir.clone(), network.clone()));
        let app_mcp = app.clone();
        let mcp_for_event = mcp.clone();
        mcp.set_listener(Arc::new(move || {
            let _ = app_mcp.emit(
                "mcp:changed",
                json!({ "configs": mcp_for_event.configs(), "states": mcp_for_event.states() }),
            );
        }));
        let saved = current
            .get("mcpServers")
            .cloned()
            .unwrap_or(Value::Array(vec![]));
        if let Ok(configs) = crate::mcp::parse_configs(&saved) {
            mcp.apply(configs, network.is_offline());
        }
        let coding = Arc::new(crate::coding::CodingSupervisor::open(data_dir.join("coding")));
        let app_event = app.clone();
        let app_runs = app.clone();
        let app_measure = app.clone();
        coding.set_hooks(
            Arc::new(move |event| {
                let _ = app_event.emit("coding:event", event);
            }),
            Arc::new(move |runs| {
                let _ = app_runs.emit("coding:runs-changed", runs);
            }),
            Arc::new(move |progress| {
                let _ = app_measure.emit("coding:measure", progress);
            }),
        );
        coding.set_outside(mcp.clone());
        coding.set_corpus(crate::measure::corpus_in(app.path().resource_dir().ok()));
        coding.set_memory(crate::memory_note::prompt_from_settings(&current));
        let packaged = !cfg!(debug_assertions) || std::env::var_os("APPIMAGE").is_some() || crate::updater::test_feed().is_some();
        let updater = Arc::new(crate::updater::Updater::new(
            current.get("updateChecks").and_then(Value::as_bool).unwrap_or(true),
            offline.clone(),
            packaged,
        ));
        let app_documents = app.clone();
        let folder = current["documentsFolder"].as_str().map(PathBuf::from);
        let documents = crate::documents::Documents::new(data_dir.join("documents"), folder, move |view| {
            let _ = app_documents.emit("documents:changed", view);
        });
        let app_dictation = app.clone();
        let dictation = Arc::new(crate::dictation::Dictation::new(data_dir.join("speech"), offline.clone(), move |event| {
            let _ = match event {
                crate::dictation::Event::Changed(view) => app_dictation.emit("dictation:changed", view),
                crate::dictation::Event::Text(text) => app_dictation.emit("dictation:text", text),
            };
        }));
        let runtime = Self {
            supervisor,
            start_last,
            discovered: Mutex::new(discovered),
            models: Mutex::new(None),
            fit_cache: Mutex::new(HashMap::new()),
            room: Mutex::new(None),
            data_dir: data_dir.clone(),
            offline,
            download_cancel: Arc::new(AtomicBool::new(false)),
            download_running: AtomicBool::new(false),
            conversations,
            downloads,
            streams: StreamHub::new(),
            mcp,
            coding,
            updater,
            slots: crate::slots::SlotCache::open(data_dir.join("slots")),
            bench: crate::bench::BenchRunner::new(),
            graphics: crate::graphics::Tester::new(),
            dictation,
            documents,
            speculation_task: Mutex::new(crate::speculation::Task::Chat),
        };
        runtime.slots.sweep(|id| runtime.conversations.get(id).is_some());
        runtime
    }

    pub fn selection(&self) -> BinarySelection {
        let binary = self.supervisor.binary_info();
        let binaries = self
            .discovered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|item| !item.path.is_empty())
            .cloned()
            .collect();
        BinarySelection { binary, binaries }
    }

    pub fn assert_stopped(&self) -> Result<(), String> {
        let phase = self.supervisor.status().phase;
        if matches!(phase.as_str(), "starting" | "loading" | "ready" | "degraded" | "stopping") {
            return Err("Stop the running server before changing the binary.".into());
        }
        Ok(())
    }

    pub fn select_binary(&self, settings: &SettingsStore, path: &str) -> Result<BinaryInfo, String> {
        self.assert_stopped()?;
        let known = self
            .discovered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|b| b.path == path)
            .map(|b| b.kind.clone())
            .unwrap_or_else(|| "unified".into());
        let info = probe_binary(&Candidate {
            path: path.into(),
            kind: known,
        })?;
        let used = crate::graphics::as_chosen(info.clone(), &settings.current());
        self.supervisor.set_binary(used.clone())?;
        // The one in the package is what is used when none is named.
        let named = (crate::store::llama().as_deref() != Some(path)).then_some(path);
        settings.patch(&serde_json::json!({ "binaryPath": named }))?;
        let mut discovered = self.discovered.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = discovered.iter_mut().find(|b| b.path == path) {
            *slot = info;
        } else {
            discovered.push(info);
        }
        Ok(used)
    }

    /// The llama.cpp in use as it was found: with its graphics, also where
    /// they are kept from it.
    fn binary_as_found(&self) -> BinaryInfo {
        let used = self.supervisor.binary_info();
        let discovered = self.discovered.lock().unwrap_or_else(|e| e.into_inner());
        discovered.iter().find(|binary| binary.path == used.path).cloned().unwrap_or(used)
    }

    pub fn graphics(&self, settings: &SettingsStore) -> crate::graphics::View {
        crate::graphics::view(&self.binary_as_found(), &settings.current(), self.graphics.is_running())
    }

    /// Run the model once on the integrated graphics and once on the processor,
    /// and use the faster from now on.
    pub fn test_graphics(&self, settings: &SettingsStore, model_path: &str, step: &dyn Fn(crate::graphics::Use)) -> Result<crate::graphics::View, String> {
        let found = self.binary_as_found();
        if !crate::graphics::view(&found, &settings.current(), false).shared {
            return Err("There is nothing to compare: the test is for graphics that are part of the processor.".into());
        }
        if self.supervisor.status().pid.is_some() {
            return Err("Stop the running server before testing — it would skew the results.".into());
        }
        if self.bench.state().is_some_and(|run| run["state"] == "running") {
            return Err("Wait for the benchmark to end before testing.".into());
        }
        let (uses, test) = self.graphics.run(&found, model_path, step)?;
        for (speed, on_gpu) in [(test.graphics, true), (test.processor, false)] {
            if let Some(speed) = speed {
                self.observe_speed(settings, model_path, speed.generation, on_gpu);
            }
        }
        self.use_for(settings, &found, uses, Some(test))
    }

    pub fn use_graphics(&self, settings: &SettingsStore, uses: crate::graphics::Use) -> Result<crate::graphics::View, String> {
        self.use_for(settings, &self.binary_as_found(), uses, None)
    }

    fn use_for(&self, settings: &SettingsStore, found: &BinaryInfo, uses: crate::graphics::Use, test: Option<crate::graphics::Test>) -> Result<crate::graphics::View, String> {
        self.assert_stopped()?;
        crate::graphics::choose(found, settings, uses, test)?;
        let current = settings.current();
        self.supervisor.set_binary(crate::graphics::as_chosen(found.clone(), &current))?;
        Ok(crate::graphics::view(found, &current, false))
    }

    pub fn list_models(&self, settings: &SettingsStore, force: bool) -> Vec<ModelEntryView> {
        let mut cache = self.models.lock().unwrap_or_else(|e| e.into_inner());
        if cache.is_none() || force {
            let dirs = settings
                .current()
                .get("modelDirs")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>())
                .unwrap_or_default();
            *cache = Some(scan_models(&library_roots(&dirs)));
        }
        cache.clone().unwrap_or_default()
    }

    pub fn invalidate_models(&self) {
        *self.models.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn remove_model(&self, settings: &SettingsStore, profiles: &crate::profiles::ProfileStore, path: &str) -> Result<u64, String> {
        let models = self.list_models(settings, false);
        if !models.iter().any(|model| model.path == path) {
            return Err("That file is not in the model library. Rescan and try again.".into());
        }
        let phase = self.supervisor.status().phase;
        let busy = matches!(phase.as_str(), "starting" | "loading" | "ready" | "degraded" | "stopping");
        let status = self.supervisor.status();
        if busy
            && (status.config.as_ref().map(|c| c.model_path.as_str()) == Some(path)
                || status.config.as_ref().and_then(|c| c.draft_model_path.as_deref()) == Some(path))
        {
            return Err("Stop the server before deleting a model it is using.".into());
        }
        let model = models.iter().find(|entry| entry.path == path).unwrap();
        let projector_in_use = busy
            && model.projector_path.as_ref().is_some_and(|projector| {
                status.config.as_ref().and_then(|c| c.mmproj_path.as_deref()) == Some(projector.as_str())
            });
        let key = crate::profiles::model_key(path);
        let dirs = settings
            .current()
            .get("modelDirs")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>())
            .unwrap_or_default();
        let roots = library_roots(&dirs);
        let freed = remove_model_and_projector(
            path,
            &models
                .iter()
                .map(|entry| RemovableModel {
                    path: entry.path.clone(),
                    projector_path: if entry.path == path && projector_in_use {
                        None
                    } else {
                        entry.projector_path.clone()
                    },
                })
                .collect::<Vec<_>>(),
            &roots,
        )?;
        profiles.forget_key(&key)?;
        self.invalidate_models();
        Ok(freed)
    }

    pub fn plan(&self, settings: &SettingsStore, req: PlanRequest) -> Result<crate::types::VramPlanView, String> {
        let models = self.list_models(settings, false);
        let meta_view = models
            .iter()
            .find(|m| m.path == req.model_path)
            .cloned()
            .or_else(|| {
                read_gguf_metadata(std::path::Path::new(&req.model_path))
                    .ok()
                    .map(|meta| crate::models::view_from_meta(meta, 0, None))
            })
            .ok_or_else(|| "Model not found. Try rescanning.".to_string())?;
        if let Some(err) = &meta_view.error {
            return Err(format!("Cannot plan for this file: {err}"));
        }
        let meta = meta_from_view(&meta_view)?;
        let binary = self.supervisor.binary_info();
        let free = read_devices(&binary).first().map(|d| d.free_mi_b);
        let speculative = {
            let resolved = if crate::speculation::is_auto(&req.speculative) {
                crate::speculation::resolve(crate::speculation::Task::Chat, &req.speculative, None, None, None).mode
            } else {
                req.speculative.clone().unwrap_or_else(|| "off".into())
            };
            speculation_for(&Some(resolved), &req.draft_model_path, &models)
        };
        let projector = projector_bytes(&req.mmproj_path, req.mmproj_offload);
        let mut input = PlanInput {
            meta,
            gpu_layers: req.gpu_layers,
            context_size: req.context_size,
            cache_type_k: req.cache_type_k,
            cache_type_v: req.cache_type_v,
            ubatch: 512,
            parallel: req.parallel,
            compute_profile: if binary.kind == "unified" {
                ComputeProfile::Modern
            } else {
                ComputeProfile::Classic
            },
            has_gpu_backend: !binary.devices.is_empty(),
            cpu_moe_layers: req.cpu_moe_layers.unwrap_or(0),
            speculative,
            projector_bytes: projector,
        };
        let flash = binary.flags.iter().any(|f| f == "--flash-attn");
        if flash {
            let choice = choose_kv_cache(&input, free, req.auto_fit);
            if choice.automatic {
                input.cache_type_k = choice.cache_type_k;
                input.cache_type_v = choice.cache_type_v;
            }
            let mut plan = plan_vram(&input, free);
            if choice.automatic {
                plan.kv_cache_auto = true;
                plan.notes.insert(0, kv_fallback_note(wanted_context(&input.meta, req.context_size, req.auto_fit)));
            }
            return Ok(plan);
        }
        Ok(plan_vram(&input, free))
    }

    pub fn plan_router(&self, settings: &SettingsStore, launch: RouterLaunch) -> Result<RouterPlanView, String> {
        launch.validate()?;
        let models = self.list_models(settings, false);
        let binary = self.supervisor.binary_info();
        let free = read_devices(&binary).first().map(|d| d.free_mi_b);
        let ids = crate::supervisor::router_ids(&launch.models.iter().map(|m| m.model_path.clone()).collect::<Vec<_>>());
        let mut planned = Vec::new();
        for (i, config) in launch.models.iter().enumerate() {
            let req = PlanRequest {
                model_path: config.model_path.clone(),
                gpu_layers: config.gpu_layers,
                context_size: config.context_size.max(1),
                cache_type_k: config.cache_type_k.clone(),
                cache_type_v: config.cache_type_v.clone(),
                parallel: config.parallel,
                cpu_moe_layers: Some(config.cpu_moe_layers),
                speculative: config.speculative.clone(),
                draft_model_path: config.draft_model_path.clone(),
                mmproj_path: config.mmproj_path.clone(),
                mmproj_offload: config.mmproj_offload,
                auto_fit: config.auto_fit,
            };
            match self.plan(settings, req) {
                Ok(plan) => planned.push(RouterPlanModel {
                    id: ids[i].clone(),
                    model_path: config.model_path.clone(),
                    total_mi_b: plan.total_mi_b,
                    context_per_slot: plan.context_per_slot,
                    error: None,
                }),
                Err(error) => planned.push(RouterPlanModel {
                    id: ids[i].clone(),
                    model_path: config.model_path.clone(),
                    total_mi_b: 0.0,
                    context_per_slot: 0,
                    error: Some(error),
                }),
            }
        }
        let _ = models;
        let pairs: Vec<(String, f64)> = planned.iter().map(|m| (m.id.clone(), m.total_mi_b)).collect();
        let (worst_case, worst_case_mi_b, fits) = router_worst_case(&pairs, launch.models_max, free);
        Ok(RouterPlanView {
            models: planned,
            free_mi_b: free,
            worst_case,
            worst_case_mi_b,
            fits,
        })
    }

    pub fn fit(&self, model_path: &str) -> Option<FitSuggestion> {
        let binary = self.supervisor.binary_info();
        let key = format!("{}::{}::{model_path}", binary.path, binary.processor_only);
        if let Some(cached) = self.fit_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return cached.clone();
        }
        // `llama fit-params` loads the model and can take half a minute. The
        // lock is not held meanwhile, so measuring one model never makes
        // another selection wait behind it.
        let measured = fit_params(&binary, model_path);
        self.fit_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, measured.clone());
        measured
    }

    /// What a model that is downloaded next could have. A list of results asks
    /// for each of its lines, so the devices are read once for all of them.
    pub fn room(&self) -> Option<Room> {
        let binary = self.supervisor.binary_info();
        let running = !matches!(self.supervisor.status().phase.as_str(), "stopped" | "crashed");
        let asked = (binary.path.clone(), binary.processor_only, running);
        let mut last = self.room.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((when, for_what, room)) = last.as_ref() {
            if *for_what == asked && when.elapsed() < Duration::from_secs(20) {
                return *room;
            }
        }
        let room = room_of(&binary, read_devices(&binary).first(), running, total_ram_bytes() as f64);
        *last = Some((Instant::now(), asked, room));
        room
    }

    pub fn machine_profile(&self, settings: &SettingsStore) -> MachineProfileView {
        let derived = crate::speed::derive(settings.current().get("calibration"));
        let vram = self.supervisor.binary_info().devices.first().map(|d| d.free_mi_b).unwrap_or(0.0);
        MachineProfileView {
            gpu_bytes_per_second: derived.gpu_bytes_per_second,
            cpu_bytes_per_second: derived.cpu_bytes_per_second,
            ceiling_tokens_per_second: derived.ceiling_tokens_per_second,
            gpu_samples: derived.gpu_samples as i64,
            cpu_samples: derived.cpu_samples as i64,
            vram_bytes: vram * 1024.0 * 1024.0,
            ram_bytes: total_ram_bytes() as f64,
            cpu_assumed: derived.cpu_bytes_per_second.is_none(),
        }
    }

    /// Fold a measured generation speed for a model into the calibration.
    pub fn observe_speed(&self, settings: &SettingsStore, model_path: &str, tokens_per_second: f64, on_gpu: bool) {
        if !(tokens_per_second.is_finite() && tokens_per_second > 0.0) {
            return;
        }
        let Ok(meta) = crate::gguf::read_gguf_metadata(std::path::Path::new(model_path)) else { return };
        let Some(active_bytes) = crate::speed::active_bytes(&meta, meta.file_size as f64) else { return };
        let sample = crate::speed::Sample { active_bytes, seconds_per_token: 1.0 / tokens_per_second, on_gpu, at: crate::logs::now_ms() as f64 };
        let next = crate::speed::add_sample(settings.current().get("calibration"), sample, crate::logs::now_ms() as f64);
        let _ = settings.patch(&json!({ "calibration": next }));
    }

    /// The check generates tokens from a model of known size, which is a
    /// bandwidth measurement: it goes into the calibration.
    pub fn health_check(&self, settings: &SettingsStore, model_path: &str, gpu_layers: i64) -> Result<crate::types::HealthCheckResult, String> {
        if self.supervisor.status().pid.is_some() {
            return Err("Stop the running server before testing the binary.".into());
        }
        let binary = self.supervisor.binary_info();
        let result = run_health_check(&binary, model_path, gpu_layers);
        if let (true, Some(speed)) = (result.ok, result.tokens_per_second) {
            self.observe_speed(settings, model_path, speed, gpu_layers > 0 && !binary.devices.is_empty());
        }
        Ok(result)
    }

    pub fn start(&self, settings: &SettingsStore, config: LaunchConfig) -> Result<ServerStatus, String> {
        *self.speculation_task.lock().unwrap_or_else(|e| e.into_inner()) = crate::speculation::Task::Chat;
        let since = self.supervisor.stops();
        self.start_for_task(settings, config, crate::speculation::Task::Chat, since)
    }

    fn start_for_task(
        &self,
        settings: &SettingsStore,
        config: LaunchConfig,
        task: crate::speculation::Task,
        since: u64,
    ) -> Result<ServerStatus, String> {
        if self.graphics.is_running() {
            return Err("The graphics are being tested. Start the model when that is done.".into());
        }
        let config = self.with_planned_kv(settings, config);
        let resolved = self.resolve_speculation(settings, &config, task);
        self.supervisor.set_launch_speculation(resolved);
        self.supervisor.start_since(config, local_api_from_settings(&settings.current()), since)
    }

    fn resolve_speculation(
        &self,
        settings: &SettingsStore,
        config: &LaunchConfig,
        task: crate::speculation::Task,
    ) -> String {
        let models = self.list_models(settings, false);
        let binary = self.supervisor.binary_info();
        let free = read_devices(&binary).first().map(|d| d.free_mi_b);
        let measurement = crate::speculation::measurement_for(&settings.current(), &config.model_path);
        let meta = models
            .iter()
            .find(|m| m.path == config.model_path)
            .and_then(|view| meta_from_view(view).ok())
            .or_else(|| read_gguf_metadata(std::path::Path::new(&config.model_path)).ok());
        let draft_meta = config.draft_model_path.as_ref().and_then(|path| {
            models.iter().find(|m| m.path == *path).and_then(|view| meta_from_view(view).ok())
        });
        let input = meta.map(|meta| PlanInput {
            meta,
            gpu_layers: if config.auto_fit { 999 } else { config.gpu_layers },
            context_size: config.context_size,
            cache_type_k: config.cache_type_k.clone(),
            cache_type_v: config.cache_type_v.clone(),
            ubatch: 512,
            parallel: config.parallel,
            compute_profile: if binary.kind == "unified" {
                ComputeProfile::Modern
            } else {
                ComputeProfile::Classic
            },
            has_gpu_backend: !binary.devices.is_empty(),
            cpu_moe_layers: config.cpu_moe_layers,
            speculative: None,
            projector_bytes: projector_bytes(&config.mmproj_path, config.mmproj_offload),
        });
        crate::speculation::resolve_launch(
            task,
            &config.speculative,
            measurement.as_ref(),
            input,
            draft_meta,
            free,
        )
        .mode
    }

    /// Switch Auto speculation to the task about to run, relaunching when the
    /// concrete mode would change. An explicit Off/MTP/n-gram/draft is left alone.
    pub fn prepare_speculation(&self, settings: &SettingsStore, task: crate::speculation::Task) -> Result<(), String> {
        *self.speculation_task.lock().unwrap_or_else(|e| e.into_inner()) = task;
        let status = self.supervisor.status();
        if status.phase != "ready" || status.router.is_some() {
            return Ok(());
        }
        let Some(config) = status.config.clone() else { return Ok(()) };
        if !crate::speculation::is_auto(&config.speculative) {
            return Ok(());
        }
        // Do not restart the server underneath another live generation.
        // The next task can use the current concrete speculation mode; Auto
        // is reconsidered when a subsequent task starts on an idle server.
        if self.streams.is_active() || self.coding.list().iter().any(|run| run.outcome == "running") {
            return Ok(());
        }
        let wanted = self.resolve_speculation(settings, &config, task);
        let current = self.supervisor.launch_speculation().unwrap_or_else(|| "off".into());
        if wanted == current {
            return Ok(());
        }
        // This stop is ours. Another one meanwhile is the person's, and holds.
        let since = self.supervisor.stops() + 1;
        self.supervisor.stop()?;
        self.start_for_task(settings, config, task, since)?;
        self.wait_until_ready()
    }

    fn wait_until_ready(&self) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10 * 60);
        loop {
            let status = self.supervisor.status();
            match status.phase.as_str() {
                "ready" => return Ok(()),
                "crashed" | "stopped" => {
                    return Err(status.error.unwrap_or_else(|| "The model stopped before it was ready.".into()));
                }
                _ => {}
            }
            if std::time::Instant::now() >= deadline {
                return Err("The model did not become ready in time.".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    pub fn start_router(&self, settings: &SettingsStore, mut launch: RouterLaunch) -> Result<ServerStatus, String> {
        let since = self.supervisor.stops();
        for config in &mut launch.models {
            *config = self.with_planned_kv(settings, config.clone());
        }
        self.supervisor.start_router(launch, local_api_from_settings(&settings.current()), since)
    }

    /// Keep f16 when it fits; otherwise launch with q8_0 on K and V.
    fn with_planned_kv(&self, settings: &SettingsStore, config: LaunchConfig) -> LaunchConfig {
        if config.embed {
            return config;
        }
        let models = self.list_models(settings, false);
        let Ok(meta) = models
            .iter()
            .find(|m| m.path == config.model_path)
            .ok_or(())
            .and_then(|view| meta_from_view(view).map_err(|_| ()))
            .or_else(|_| read_gguf_metadata(std::path::Path::new(&config.model_path)).map_err(|_| ()))
        else {
            return config;
        };
        let binary = self.supervisor.binary_info();
        let free = read_devices(&binary).first().map(|d| d.free_mi_b);
        let speculative = speculation_for(&config.speculative, &config.draft_model_path, &models);
        let projector = projector_bytes(&config.mmproj_path, config.mmproj_offload);
        let input = PlanInput {
            meta,
            gpu_layers: if config.auto_fit { 999 } else { config.gpu_layers },
            context_size: config.context_size,
            cache_type_k: config.cache_type_k.clone(),
            cache_type_v: config.cache_type_v.clone(),
            ubatch: 512,
            parallel: config.parallel,
            compute_profile: if binary.kind == "unified" {
                ComputeProfile::Modern
            } else {
                ComputeProfile::Classic
            },
            has_gpu_backend: !binary.devices.is_empty(),
            cpu_moe_layers: config.cpu_moe_layers,
            speculative,
            projector_bytes: projector,
        };
        if binary.devices.is_empty() {
            let sized = crate::memory::available_ram_mib()
                .and_then(|available| crate::speculation::size_without_gpu(&config, &input.meta, input.compute_profile, available));
            if let Some((sized, note)) = sized {
                self.supervisor.note(note);
                return sized;
            }
        }
        apply_kv_fallback(
            &config,
            &input,
            free,
            binary.flags.iter().any(|f| f == "--flash-attn"),
        )
    }

    pub fn install_official(
        &self,
        settings: &SettingsStore,
        network: &NetworkGate,
        app: &AppHandle,
        backend: &str,
        channel: &str,
    ) -> Result<BinarySelection, String> {
        crate::store::assert_may_download_llama()?;
        if network.is_offline() {
            return Err(crate::network::OFFLINE_MESSAGE.into());
        }
        self.assert_stopped()?;
        let _running = Running::claim(&self.download_running).ok_or("A download is already running.")?;
        self.download_cancel.store(false, Ordering::SeqCst);
        self.offline.store(network.is_offline(), Ordering::SeqCst);
        let hold = network.hold(crate::network::NetReason::Llama);
        {
            let _hold = hold?;
            let client = ReleaseClient::github(self.offline.clone(), self.download_cancel.clone());
            let last = std::sync::Mutex::new(0u64);
            let app_progress = app.clone();
            let installed = client.install(&llama_root(&self.data_dir), backend, channel, &|received, total| {
                let now = crate::logs::now_ms();
                let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
                if received != total && now.saturating_sub(*last) < 100 {
                    return;
                }
                *last = now;
                let _ = app_progress.emit(
                    "official:progress",
                    crate::types::LlamaDownloadProgress { received, total },
                );
            })?;
            remember_managed_build(
                settings,
                &installed.tag,
                &installed.backend,
                &installed.llama_path.to_string_lossy(),
                &installed.digest,
            )?;
            self.place_binary(settings, installed.binary)
        }
    }

    fn place_binary(&self, settings: &SettingsStore, binary: BinaryInfo) -> Result<BinarySelection, String> {
        self.supervisor.set_binary(crate::graphics::as_chosen(binary.clone(), &settings.current()))?;
        let mut discovered = self.discovered.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = discovered.iter_mut().find(|b| b.path == binary.path) {
            *slot = binary;
        } else {
            discovered.insert(0, binary);
        }
        drop(discovered);
        Ok(self.selection())
    }

    /// Look for a new release, if checks are on. The badge says so meanwhile.
    pub fn check_app_update(&self, network: &NetworkGate) -> crate::updater::UpdateState {
        self.updater.set_offline(network.is_offline());
        if !self.updater.may_check() {
            return self.updater.state();
        }
        let Ok(_asking) = network.hold(crate::network::NetReason::Update) else { return self.updater.state() };
        self.updater.check()
    }

    pub fn llama_update_view(&self, settings: &SettingsStore) -> Value {
        crate::llama_update::view(&settings.current(), &self.supervisor.binary_info().path)
    }

    /// The day's check, when it is on and due. Resolves the pinned tag; does not download.
    pub fn check_llama_update(&self, settings: &SettingsStore, network: &NetworkGate) -> crate::llama_update::Outcome {
        let path = self.supervisor.binary_info().path;
        crate::llama_update::run_check(settings, &path, crate::logs::now_ms(), &|backend| {
            let hold = network.hold(crate::network::NetReason::Llama).ok()?;
            let client = ReleaseClient::github(self.offline.clone(), Arc::new(AtomicBool::new(false)));
            let answer = client.resolve(backend, "pinned").map(|asset| asset.tag);
            drop(hold);
            (!network.is_offline()).then_some(answer)
        })
    }

    /// Install the pinned build the check offered. Settings change only after
    /// the new binary has passed its probe; the replaced build is kept to go back to.
    pub fn install_llama_update(&self, settings: &SettingsStore, network: &NetworkGate, app: &AppHandle) -> Result<BinarySelection, String> {
        crate::store::assert_may_download_llama()?;
        if network.is_offline() {
            return Err(crate::network::OFFLINE_MESSAGE.into());
        }
        self.assert_stopped()?;
        let current = settings.current();
        let managed = managed_from_settings(&current)
            .filter(|m| m.path == self.supervisor.binary_info().path)
            .ok_or_else(|| "A build you chose yourself is left as it is.".to_string())?;
        if self.llama_update_view(settings)["offerTag"].is_null() {
            return Err("No newer official build is available.".into());
        }
        let _running = Running::claim(&self.download_running).ok_or("A download is already running.")?;
        self.download_cancel.store(false, Ordering::SeqCst);
        {
            let _hold = network.hold(crate::network::NetReason::Llama)?;
            let client = ReleaseClient::github(self.offline.clone(), self.download_cancel.clone());
            let asset = client.resolve(&managed.backend, "pinned")?;
            let installed_number = crate::llama_update::tag_build_number(&managed.tag);
            let now = crate::llama_manage::iso_of(crate::logs::now_ms());
            if crate::llama_update::newer_official_build(installed_number, crate::llama_update::tag_build_number(&asset.tag)).is_none() || asset.backend != managed.backend {
                settings.patch(&json!({ "llamaCheckedAt": now, "llamaUpdateOffer": null }))?;
                return Err("No newer official build is available.".into());
            }
            settings.patch(&json!({ "llamaCheckedAt": now, "llamaUpdateOffer": { "tag": asset.tag, "backend": managed.backend } }))?;
            let last = std::sync::Mutex::new(0u64);
            let installed = client.install_resolved(&llama_root(&self.data_dir), &asset, &|received, total| {
                let now = crate::logs::now_ms();
                let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
                if received != total && now.saturating_sub(*last) < 100 {
                    return;
                }
                *last = now;
                let _ = app.emit("official:progress", crate::types::LlamaDownloadProgress { received, total });
            })?;
            settings.patch(&crate::llama_update::after_install(&managed))?;
            remember_managed_build(settings, &installed.tag, &installed.backend, &installed.llama_path.to_string_lossy(), &installed.digest)?;
            self.place_binary(settings, installed.binary)
        }
    }

    /// Select the build an update replaced. It is already on disk, so this
    /// probes it and does not download; a failed probe leaves the current build.
    pub fn restore_llama_update(&self, settings: &SettingsStore) -> Result<BinarySelection, String> {
        self.assert_stopped()?;
        if self.download_running.load(Ordering::SeqCst) {
            return Err("A download is already running.".into());
        }
        let current = settings.current();
        let left = managed_from_settings(&current)
            .filter(|m| m.path == self.supervisor.binary_info().path)
            .ok_or_else(|| "A build you chose yourself is left as it is.".to_string())?;
        let previous: crate::types::ManagedBuild = current
            .get("llamaRollback")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .filter(|p: &crate::types::ManagedBuild| p.path != left.path)
            .ok_or_else(|| "There is no earlier official build to go back to.".to_string())?;
        managed_directory(&llama_root(&self.data_dir), &previous.path)?;
        let binary = crate::probe::probe_binary(&crate::probe::Candidate { path: previous.path.clone(), kind: "unified".into() })?;
        settings.patch(&json!({ "binaryPath": previous.path, "managedBuild": previous }))?;
        settings.patch(&crate::llama_update::after_restore(&left, &previous.tag))?;
        self.place_binary(settings, binary)
    }

    pub fn cancel_download(&self) {
        self.download_cancel.store(true, Ordering::SeqCst);
    }

    pub fn remove_official(&self, settings: &SettingsStore) -> Result<BinarySelection, String> {
        let managed = managed_from_settings(&settings.current()).ok_or_else(|| "No official build is installed.".to_string())?;
        self.assert_stopped()?;
        let running = self.supervisor.status().pid.map(|_| self.supervisor.binary_info().path);
        if let Some(blocked) = removal_blocked(running.as_deref(), &managed.path) {
            return Err(blocked);
        }
        delete_managed_dir(&llama_root(&self.data_dir), &managed.path)?;
        let cleared = forget_managed_build(settings)?;
        {
            let mut discovered = self.discovered.lock().unwrap_or_else(|e| e.into_inner());
            discovered.retain(|item| item.path != managed.path);
            if cleared || self.supervisor.binary_info().path == managed.path {
                let next = discovered.iter().find(|item| !item.path.is_empty()).cloned().unwrap_or_else(missing_binary);
                let _ = self.supervisor.set_binary(crate::graphics::as_chosen(next, &settings.current()));
            }
        }
        Ok(self.selection())
    }

    pub fn open_official(&self, settings: &SettingsStore) -> Result<(), String> {
        let managed = managed_from_settings(&settings.current()).ok_or_else(|| "No official build is installed.".to_string())?;
        let dir = managed_directory(&llama_root(&self.data_dir), &managed.path)?;
        crate::nav::open_in_desktop(dir)
    }

    pub fn pick_binary(&self, settings: &SettingsStore) -> Result<Option<BinarySelection>, String> {
        self.assert_stopped()?;
        let picked = rfd::FileDialog::new()
            .set_title("Choose a llama.cpp binary")
            .pick_file();
        let Some(path) = picked else { return Ok(None) };
        self.select_binary(settings, &path.to_string_lossy())?;
        Ok(Some(self.selection()))
    }

    pub fn shutdown(&self) {
        self.cancel_download();
        self.dictation.shutdown();
        self.mcp.shutdown();
        self.coding.shutdown();
        self.supervisor.shutdown();
    }

    pub fn sync_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
        self.downloads.set_offline(offline);
        self.dictation.set_offline(offline);
        self.mcp.set_offline(offline);
        if offline {
            self.cancel_download();
        }
    }
}

fn speculation_for(mode: &Option<String>, draft: &Option<String>, models: &[ModelEntryView]) -> Option<Speculation> {
    match mode.as_deref() {
        Some("mtp") => Some(Speculation::Mtp),
        Some("ngram") => Some(Speculation::Ngram),
        Some("draft") => {
            let path = draft.as_ref()?;
            let view = models.iter().find(|m| m.path == *path && m.error.is_none())?;
            meta_from_view(view).ok().map(Speculation::Draft)
        }
        _ => None,
    }
}

fn projector_bytes(path: &Option<String>, offload: Option<bool>) -> Option<u64> {
    let path = path.as_ref()?;
    if offload == Some(false) {
        return None;
    }
    std::fs::metadata(path).ok().map(|m| m.len())
}

pub fn gpu_sensors() -> Vec<crate::types::GpuSensor> {
    read_host_gpu_sensors()
}

/// The model that runs now makes room for the next one, so what it takes counts
/// as free. A little of a card's memory is always in use.
fn room_of(binary: &BinaryInfo, device: Option<&crate::types::GpuDevice>, running: bool, ram_bytes: f64) -> Option<Room> {
    let profile = if binary.kind == "unified" { ComputeProfile::Modern } else { ComputeProfile::Classic };
    (!binary.path.is_empty()).then(|| Room {
        vram_mib: device.map(|d| if running { d.free_mi_b.max(d.total_mi_b * 0.9) } else { d.free_mi_b }),
        ram_bytes,
        profile,
    })
}

pub fn binary_devices(runtime: &Runtime) -> Vec<crate::types::GpuDevice> {
    read_devices(&runtime.supervisor.binary_info())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_model_makes_room_for_the_next_one() {
        let binary = BinaryInfo { path: "llama".into(), kind: "unified".into(), ..missing_binary() };
        let card = crate::types::GpuDevice { id: "Vulkan0".into(), name: "Card".into(), total_mi_b: 8000.0, free_mi_b: 1500.0 };
        let vram = |device, running| room_of(&binary, device, running, 16e9).unwrap().vram_mib;
        assert_eq!(vram(Some(&card), false), Some(1500.0));
        assert_eq!(vram(Some(&card), true), Some(7200.0));
        assert_eq!(vram(None, true), None);
        assert!(room_of(&missing_binary(), Some(&card), false, 16e9).is_none());
    }

    fn store(label: &str) -> (Arc<SettingsStore>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lb-rt-{label}-{}-{}", std::process::id(), crate::logs::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        (Arc::new(SettingsStore::open(dir.join("settings.json"))), dir)
    }

    #[test]
    fn a_download_that_unwinds_does_not_block_the_next_one() {
        let flag = AtomicBool::new(false);
        let held = Running::claim(&flag).unwrap();
        assert!(Running::claim(&flag).is_none(), "one at a time");
        drop(held);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _running = Running::claim(&flag).unwrap();
            panic!("mid-download");
        }));
        assert!(unwound.is_err());
        assert!(Running::claim(&flag).is_some());
    }

    /// The MCP list was written to the file beside the settings store, so the
    /// store's cache never had it, and the next unrelated save (a theme
    /// change) wrote the old list back.
    #[test]
    fn a_saved_mcp_server_survives_the_next_settings_change() {
        let (settings, dir) = store("mcp");
        let configs = crate::mcp::parse_configs(&json!([
            { "id": "files", "name": "Files", "command": "/usr/bin/true", "args": ["--ro"], "enabled": true }
        ]))
        .unwrap();
        persist_mcp_servers(&settings, &configs);
        settings.patch(&json!({ "theme": "dark" })).unwrap();
        let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
        assert_eq!(on_disk["theme"], "dark");
        assert_eq!(on_disk["mcpServers"][0]["id"], "files");
        assert_eq!(on_disk["mcpServers"][0]["args"][0], "--ro");
        assert_eq!(settings.current()["mcpServers"][0]["id"], "files");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
