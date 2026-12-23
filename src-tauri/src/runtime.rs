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
use crate::hf::{download_dir, history_from_settings, DownloadManager, HfClient};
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
use crate::vram_planner::{plan_vram, router_worst_case, ComputeProfile, PlanInput, Speculation};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

/// Save the MCP server list through the app's settings store. Writing the
/// file beside it would leave the store's cache without the change, and the
/// next unrelated save would write the old list back.
pub fn persist_mcp_servers(settings: &SettingsStore, configs: &[crate::mcp::McpServerConfig]) {
    let _ = settings.patch(&json!({ "mcpServers": configs }));
}

pub struct Runtime {
    pub supervisor: Supervisor,
    pub discovered: Mutex<Vec<BinaryInfo>>,
    pub models: Mutex<Option<Vec<ModelEntryView>>>,
    pub fit_cache: Mutex<HashMap<String, Option<FitSuggestion>>>,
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
    pub bench: crate::phase5::BenchRunner,
    pub reader: crate::phase5::Reader,
}

impl Runtime {
    pub fn boot(
        data_dir: PathBuf,
        settings: Arc<SettingsStore>,
        app: AppHandle,
        network: &NetworkGate,
        profiles: Arc<crate::profiles::ProfileStore>,
    ) -> Self {
        let current = settings.current();
        let (discovered, chosen) = crate::llama_manage::choose_binary(&current);
        let app_status = app.clone();
        let app_log = app.clone();
        // A launch is worth keeping once it reaches ready, not before.
        let recorder = crate::recorder::Recorder::new(profiles);
        let supervisor = Supervisor::new(
            chosen,
            data_dir.join("server.json"),
            Arc::new(move |status| {
                recorder.observe(&status);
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
        let mcp = Arc::new(crate::mcp::McpRegistry::new(move |configs| persist_mcp_servers(&persist_settings, configs)));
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
        let packaged = !cfg!(debug_assertions) || std::env::var_os("APPIMAGE").is_some() || crate::updater::test_feed().is_some();
        let updater = Arc::new(crate::updater::Updater::new(
            current.get("updateChecks").and_then(Value::as_bool).unwrap_or(true),
            offline.clone(),
            packaged,
        ));
        let runtime = Self {
            supervisor,
            discovered: Mutex::new(discovered),
            models: Mutex::new(None),
            fit_cache: Mutex::new(HashMap::new()),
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
            bench: crate::phase5::BenchRunner::new(),
            reader: crate::phase5::Reader::new(),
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
        self.supervisor.set_binary(info.clone())?;
        settings.patch(&serde_json::json!({ "binaryPath": path }))?;
        let mut discovered = self.discovered.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = discovered.iter_mut().find(|b| b.path == path) {
            *slot = info.clone();
        } else {
            discovered.push(info.clone());
        }
        Ok(info)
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
        let speculative = speculation_for(&req.speculative, &req.draft_model_path, &models);
        let projector = projector_bytes(&req.mmproj_path, req.mmproj_offload);
        let input = PlanInput {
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
        let key = format!("{}::{model_path}", binary.path);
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

    pub fn machine_profile(&self, settings: &SettingsStore) -> MachineProfileView {
        let derived = derive_calibration(settings.current().get("calibration"));
        let vram = self.supervisor.binary_info().devices.first().map(|d| d.free_mi_b).unwrap_or(0.0);
        MachineProfileView {
            gpu_bytes_per_second: derived.0,
            cpu_bytes_per_second: derived.1,
            ceiling_tokens_per_second: derived.2,
            gpu_samples: derived.3,
            cpu_samples: derived.4,
            vram_bytes: vram * 1024.0 * 1024.0,
            ram_bytes: total_ram_bytes() as f64,
            cpu_assumed: derived.1.is_none(),
        }
    }

    pub fn health_check(&self, model_path: &str, gpu_layers: i64) -> Result<crate::types::HealthCheckResult, String> {
        if self.supervisor.status().pid.is_some() {
            return Err("Stop the running server before testing the binary.".into());
        }
        Ok(run_health_check(&self.supervisor.binary_info(), model_path, gpu_layers))
    }

    pub fn start(&self, settings: &SettingsStore, config: LaunchConfig) -> Result<ServerStatus, String> {
        self.supervisor.start(config, local_api_from_settings(&settings.current()))
    }

    pub fn start_router(&self, settings: &SettingsStore, launch: RouterLaunch) -> Result<ServerStatus, String> {
        self.supervisor.start_router(launch, local_api_from_settings(&settings.current()))
    }

    pub fn install_official(
        &self,
        settings: &SettingsStore,
        network: &NetworkGate,
        app: &AppHandle,
        backend: &str,
        channel: &str,
    ) -> Result<BinarySelection, String> {
        if network.is_offline() {
            return Err(crate::network::OFFLINE_MESSAGE.into());
        }
        self.assert_stopped()?;
        if self.download_running.swap(true, Ordering::SeqCst) {
            return Err("A download is already running.".into());
        }
        self.download_cancel.store(false, Ordering::SeqCst);
        self.offline.store(network.is_offline(), Ordering::SeqCst);
        let hold = network.hold(crate::network::NetReason::Llama);
        let result = (|| {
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
            self.supervisor.set_binary(installed.binary.clone())?;
            let mut discovered = self.discovered.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(slot) = discovered.iter_mut().find(|b| b.path == installed.binary.path) {
                *slot = installed.binary;
            } else {
                discovered.insert(0, installed.binary);
            }
            Ok(self.selection())
        })();
        self.download_running.store(false, Ordering::SeqCst);
        result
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
                let _ = self.supervisor.set_binary(next);
            }
        }
        Ok(self.selection())
    }

    pub fn open_official(&self, settings: &SettingsStore) -> Result<(), String> {
        let managed = managed_from_settings(&settings.current()).ok_or_else(|| "No official build is installed.".to_string())?;
        let dir = managed_directory(&llama_root(&self.data_dir), &managed.path)?;
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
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
        self.mcp.shutdown();
        self.coding.shutdown();
        self.supervisor.shutdown();
    }

    pub fn sync_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
        self.downloads.set_offline(offline);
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

fn derive_calibration(value: Option<&Value>) -> (Option<f64>, Option<f64>, Option<f64>, i64, i64) {
    let samples = value
        .and_then(|v| v.get("samples"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let gpu: Vec<&Value> = samples.iter().filter(|s| s.get("onGpu").and_then(Value::as_bool) == Some(true)).collect();
    let cpu: Vec<&Value> = samples.iter().filter(|s| s.get("onGpu").and_then(Value::as_bool) != Some(true)).collect();
    let gpu_fit = fit_samples(&gpu);
    let cpu_fit = fit_samples(&cpu);
    (gpu_fit.0, cpu_fit.0, gpu_fit.1, gpu.len() as i64, cpu.len() as i64)
}

fn fit_samples(samples: &[&Value]) -> (Option<f64>, Option<f64>) {
    if samples.is_empty() {
        return (None, None);
    }
    if samples.len() == 1 {
        let bytes = samples[0].get("activeBytes").and_then(Value::as_f64).unwrap_or(0.0);
        let secs = samples[0].get("secondsPerToken").and_then(Value::as_f64).unwrap_or(0.0);
        if secs > 0.0 {
            return (Some(bytes / secs), None);
        }
        return (None, None);
    }
    let best = samples.iter().max_by(|a, b| {
        let ra = a.get("activeBytes").and_then(Value::as_f64).unwrap_or(0.0)
            / a.get("secondsPerToken").and_then(Value::as_f64).unwrap_or(1.0);
        let rb = b.get("activeBytes").and_then(Value::as_f64).unwrap_or(0.0)
            / b.get("secondsPerToken").and_then(Value::as_f64).unwrap_or(1.0);
        ra.partial_cmp(&rb).unwrap_or(std::cmp::Ordering::Equal)
    });
    let bandwidth = best.and_then(|s| {
        let bytes = s.get("activeBytes").and_then(Value::as_f64)?;
        let secs = s.get("secondsPerToken").and_then(Value::as_f64)?;
        (secs > 0.0).then_some(bytes / secs)
    });
    (bandwidth, None)
}

pub fn gpu_sensors() -> Vec<crate::types::GpuSensor> {
    read_host_gpu_sensors()
}

pub fn binary_devices(runtime: &Runtime) -> Vec<crate::types::GpuDevice> {
    read_devices(&runtime.supervisor.binary_info())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(label: &str) -> (Arc<SettingsStore>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lb-rt-{label}-{}-{}", std::process::id(), crate::logs::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        (Arc::new(SettingsStore::open(dir.join("settings.json"))), dir)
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
