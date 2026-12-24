//! Hugging Face search, file listing, and resumable GGUF downloads.
//!
//! Search and listing match Electron's `downloads.ts`. The transfer itself
//! writes a `.part` file, resumes with Range, verifies SHA-256 when Hugging
//! Face published one, and renames into place. Offline mode blocks every
//! outbound request.

use crate::conversations::{now_ms, uuid_v4};
use crate::gguf::{parse_gguf_header, GgufMetadata, GgufValue, ParseOptions};
use crate::network::OFFLINE_MESSAGE;
use crate::probe::read_devices;
use crate::settings::SettingsStore;
use crate::types::BinaryInfo;
use crate::speed::{comfort_of, estimate_speed, MachineProfile};
use crate::vram_planner::{kv_cache_bytes, plan_vram, ComputeProfile, PlanInput};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const HF_API: &str = "https://huggingface.co/api";
const MODEL_SEARCH_LIMIT: usize = 48;
const MODEL_SEARCH_FETCH: usize = 100;
const HEADER_BYTES: u64 = 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 80 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfModel {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
    pub gated: bool,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfFile {
    pub path: String,
    pub size: u64,
    pub shard: bool,
    pub is_projector: bool,
    pub is_draft: bool,
    #[serde(skip)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadJob {
    pub id: String,
    pub repo: String,
    pub file: String,
    pub expected_bytes: u64,
    pub received_bytes: u64,
    pub state: String,
    pub error: Option<String>,
    pub model_path: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_disk: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFit {
    pub file: String,
    pub verdict: String,
    pub total_mi_b: Option<f64>,
    pub max_gpu_layers: Option<i64>,
    pub note: Option<String>,
    pub tokens_per_second: Option<f64>,
    pub comfort: String,
    pub moe: bool,
    pub placement: String,
    pub speed_notes: Vec<String>,
}

pub struct HfClient {
    pub api_origin: String,
    pub allow_private: bool,
    pub offline: Arc<AtomicBool>,
}

impl HfClient {
    pub fn production(offline: Arc<AtomicBool>) -> Self {
        Self {
            api_origin: "https://huggingface.co".into(),
            allow_private: false,
            offline,
        }
    }

    pub fn guard(&self) -> Result<(), String> {
        if self.offline.load(Ordering::SeqCst) {
            Err(OFFLINE_MESSAGE.into())
        } else {
            Ok(())
        }
    }

    pub fn search(&self, query: &str, chat_only: bool) -> Result<Vec<HfModel>, String> {
        self.guard()?;
        let q = query.trim();
        let mut url = format!(
            "{}/api/models?filter=gguf&sort=downloads&direction=-1&limit={}",
            self.api_origin.trim_end_matches('/'),
            if q.is_empty() {
                MODEL_SEARCH_FETCH
            } else {
                MODEL_SEARCH_FETCH.min(MODEL_SEARCH_LIMIT * 4).max(MODEL_SEARCH_LIMIT)
            }
        );
        if q.is_empty() {
            url.push_str("&pipeline_tag=text-generation");
        } else {
            url.push_str("&search=");
            url.push_str(&urlencoding(q));
        }
        let raw: Vec<Value> = self.get_json(&url)?;
        let models: Vec<HfModel> = raw
            .into_iter()
            .filter_map(|item| {
                Some(HfModel {
                    id: item.get("id")?.as_str()?.to_string(),
                    downloads: item.get("downloads").and_then(Value::as_u64).unwrap_or(0),
                    likes: item.get("likes").and_then(Value::as_u64).unwrap_or(0),
                    gated: match item.get("gated") {
                        Some(Value::Bool(v)) => *v,
                        Some(Value::String(s)) => !s.is_empty(),
                        _ => false,
                    },
                    last_modified: item.get("lastModified").and_then(Value::as_str).map(str::to_string),
                })
            })
            .collect();
        let listed = if chat_only {
            models.into_iter().filter(|model| !is_draft_companion_name(&model.id)).collect()
        } else {
            models
        };
        Ok(distinct_models(&listed, q.is_empty()).into_iter().take(MODEL_SEARCH_LIMIT).collect())
    }

    pub fn list_files(&self, repo: &str) -> Result<Vec<HfFile>, String> {
        self.guard()?;
        validate_repo(repo)?;
        let url = format!(
            "{}/api/models/{repo}/tree/main",
            self.api_origin.trim_end_matches('/')
        );
        let raw: Vec<Value> = self.get_json(&url)?;
        let mut files: Vec<HfFile> = raw
            .into_iter()
            .filter_map(|item| {
                let path = item.get("path")?.as_str()?.to_string();
                if !path.to_ascii_lowercase().ends_with(".gguf") {
                    return None;
                }
                let shard = is_shard_name(&path);
                if shard && !is_first_shard(&path) {
                    return None;
                }
                Some(HfFile {
                    size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
                    is_projector: is_projector_name(&path),
                    is_draft: is_draft_companion_name(&path),
                    sha256: lfs_sha256(&item),
                    shard,
                    path,
                })
            })
            .collect();
        files.sort_by(|a, b| a.size.cmp(&b.size));
        Ok(files)
    }

    /// `calibration` is this machine's measured speed; without it no speed is claimed.
    pub fn estimate_fit(&self, repo: &str, files: &[HfFile], binary: &BinaryInfo, calibration: Option<&Value>) -> Result<Vec<RemoteFit>, String> {
        self.guard()?;
        let free = read_devices(binary).first().map(|d| d.free_mi_b);
        let machine = free.and_then(|free| MachineProfile::from_calibration(calibration, free, crate::memory::total_ram_bytes() as f64));
        let profile = if binary.kind == "unified" {
            ComputeProfile::Modern
        } else {
            ComputeProfile::Classic
        };
        let has_gpu = !binary.devices.is_empty();
        let mut groups: HashMap<String, Vec<&HfFile>> = HashMap::new();
        for file in files {
            groups.entry(base_model_name(&file.path)).or_default().push(file);
        }
        let mut out = Vec::new();
        for group in groups.values() {
            let smallest = group.iter().min_by_key(|file| file.size).copied();
            let shape = smallest.and_then(|file| self.fetch_header(repo, &file.path).ok().flatten());
            for file in group {
                let Some(shape) = shape.as_ref() else {
                    out.push(unknown_fit(&file.path));
                    continue;
                };
                let Some(free_mib) = free else {
                    out.push(unknown_fit(&file.path));
                    continue;
                };
                let mut meta = shape.clone();
                meta.path = file.path.clone();
                meta.file_name = file.path.rsplit('/').next().unwrap_or(&file.path).to_string();
                meta.file_size = file.size;
                let plan = plan_vram(
                    &PlanInput {
                        meta: meta.clone(),
                        gpu_layers: 999,
                        context_size: CONTEXT_FOR_ESTIMATE,
                        cache_type_k: "f16".into(),
                        cache_type_v: "f16".into(),
                        ubatch: 512,
                        parallel: 1,
                        compute_profile: profile,
                        has_gpu_backend: has_gpu,
                        cpu_moe_layers: 0,
                        speculative: None,
                        projector_bytes: None,
                    },
                    Some(free_mib),
                );
                let offloaded = if plan.fits == Some(true) {
                    plan.total_layers
                } else {
                    plan.max_gpu_layers.unwrap_or(0)
                };
                // Speed is a separate question from fit: a mixture of experts that
                // does not fit in VRAM can still be usable, so the verdict follows
                // the placement when there is one.
                let speed = machine.as_ref().map(|machine| estimate_speed(&meta, machine, file.size as f64));
                let placement = speed.as_ref().map(|s| s.placement).unwrap_or("");
                let short_context = shape
                    .context_length
                    .filter(|n| *n > 0 && *n < CONTEXT_FOR_ESTIMATE)
                    .map(|n| format!("trained for {n} tokens"));
                let kv = (placement == "hybrid-moe").then(|| hybrid_kv_note(&meta, free_mib)).flatten();
                let note = [short_context, kv].into_iter().flatten().collect::<Vec<_>>().join(" ");
                let tokens_per_second = speed.as_ref().and_then(|s| s.tokens_per_second);
                out.push(RemoteFit {
                    file: file.path.clone(),
                    verdict: verdict_for(offloaded, plan.total_layers, placement).into(),
                    total_mi_b: Some(plan.total_mi_b.round()),
                    max_gpu_layers: plan.max_gpu_layers,
                    note: (!note.is_empty()).then_some(note),
                    tokens_per_second,
                    comfort: comfort_of(tokens_per_second).into(),
                    moe: speed.as_ref().map(|s| s.moe).unwrap_or(meta.expert_count.unwrap_or(0) > 0),
                    placement: speed.as_ref().map(|s| s.placement).unwrap_or("gpu").into(),
                    speed_notes: speed.map(|s| s.notes).unwrap_or_default(),
                });
            }
        }
        Ok(out)
    }

    fn fetch_header(&self, repo: &str, file: &str) -> Result<Option<GgufMetadata>, String> {
        let url = resolve_url(&self.api_origin, repo, file);
        let bytes = self.get_range(&url, HEADER_BYTES)?;
        let header = parse_gguf_header(&bytes, ParseOptions { tensors: false, allow_truncated: true })?;
        Ok(metadata_from_remote(file, &header))
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<T, String> {
        let body = self.get_bytes(url, 8 * 1024 * 1024)?;
        serde_json::from_slice(&body).map_err(|_| "Hugging Face search failed.".to_string())
    }

    fn get_bytes(&self, url: &str, cap: usize) -> Result<Vec<u8>, String> {
        self.guard()?;
        let mut body = Vec::new();
        self.stream(url, None, |chunk| {
            if body.len() + chunk.len() > cap {
                return Err("Hugging Face sent too much data.".into());
            }
            body.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(body)
    }

    fn get_range(&self, url: &str, bytes: u64) -> Result<Vec<u8>, String> {
        self.guard()?;
        let mut body = Vec::new();
        self.stream(url, Some(bytes), |chunk| {
            body.extend_from_slice(chunk);
            if body.len() as u64 > bytes {
                body.truncate(bytes as usize);
            }
            Ok(())
        })?;
        Ok(body)
    }

    pub fn stream(
        &self,
        url: &str,
        range_end: Option<u64>,
        mut on_chunk: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<u16, String> {
        self.stream_from(url, range_end, None, &AtomicBool::new(false), |chunk| on_chunk(chunk))
    }

    pub fn stream_from(
        &self,
        url: &str,
        range_end: Option<u64>,
        resume_from: Option<u64>,
        cancel: &AtomicBool,
        mut on_chunk: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<u16, String> {
        self.guard()?;
        let mut current = url.to_string();
        for hop in 0..=5 {
            if cancel.load(Ordering::SeqCst) {
                return Err("Download cancelled.".into());
            }
            self.assert_url(&current)?;
            let client = reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(if range_end.is_some() { 20 } else { 60 * 30 }))
                .user_agent(format!("Lowerbeam/{}", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|e| e.to_string())?;
            let mut req = client.get(&current);
            if let Some(end) = range_end {
                req = req.header("Range", format!("bytes=0-{}", end.saturating_sub(1)));
            } else if let Some(start) = resume_from.filter(|n| *n > 0) {
                req = req.header("Range", format!("bytes={start}-"));
            }
            let mut response = req.send().map_err(|e| format!("Could not reach Hugging Face: {e}"))?;
            let status = response.status();
            if status.is_redirection() {
                if hop == 5 {
                    return Err("Stopped after 5 redirects.".into());
                }
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| "Hugging Face redirected without a Location.".to_string())?;
                current = join_redirect(&current, location)?;
                continue;
            }
            if !status.is_success() {
                return Err(format!("Hugging Face request failed (HTTP {})", status.as_u16()));
            }
            let mut buf = [0u8; 64 * 1024];
            loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err("Download cancelled.".into());
                }
                let n = response.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                on_chunk(&buf[..n])?;
            }
            return Ok(status.as_u16());
        }
        Err("Stopped after 5 redirects.".into())
    }

    fn assert_url(&self, url: &str) -> Result<(), String> {
        let parsed = url::Url::parse(url).map_err(|_| "That Hugging Face URL is not a URL.".to_string())?;
        if parsed.scheme() != "https" && !(self.allow_private && parsed.scheme() == "http") {
            return Err("Hugging Face is contacted over HTTPS only.".into());
        }
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if self.allow_private && (host == "127.0.0.1" || host == "localhost") {
            return Ok(());
        }
        if host == "huggingface.co" || host.ends_with(".huggingface.co") || host.ends_with(".hf.co") {
            return Ok(());
        }
        Err("That download host is not Hugging Face.".into())
    }
}

pub struct DownloadManager {
    jobs: Mutex<HashMap<String, DownloadJob>>,
    queued: Mutex<Vec<DownloadJob>>,
    finished: Mutex<Vec<DownloadJob>>,
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    dest_dir: Mutex<PathBuf>,
    client: Mutex<HfClient>,
    /// The app's own settings store. Writing the file through a second store
    /// would leave this one's cache stale, and its next save would undo it.
    settings: Option<Arc<SettingsStore>>,
}

impl DownloadManager {
    pub fn new(dest_dir: PathBuf, client: HfClient, history: Vec<DownloadJob>, settings: Option<Arc<SettingsStore>>) -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
            queued: Mutex::new(Vec::new()),
            finished: Mutex::new(history.into_iter().take(20).collect()),
            cancels: Mutex::new(HashMap::new()),
            dest_dir: Mutex::new(dest_dir),
            client: Mutex::new(client),
            settings,
        }
    }

    /// Save the history as it stands. Called with the list locked, so two
    /// downloads finishing together are written in the order they were
    /// recorded, each from the list that holds both.
    fn persist(&self, history: &[DownloadJob]) {
        if let Some(settings) = &self.settings {
            let _ = settings.patch(&json!({ "downloadHistory": history }));
        }
    }

    pub fn set_offline(&self, offline: bool) {
        self.client.lock().unwrap_or_else(|e| e.into_inner()).offline.store(offline, Ordering::SeqCst);
        if offline {
            self.cancel_all();
        }
    }

    pub fn set_dest(&self, dest: PathBuf) {
        *self.dest_dir.lock().unwrap_or_else(|e| e.into_inner()) = dest;
    }

    pub fn list(&self) -> Vec<DownloadJob> {
        let mut jobs: Vec<DownloadJob> = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        jobs.extend(self.queued.lock().unwrap_or_else(|e| e.into_inner()).clone());
        jobs.extend(self.finished.lock().unwrap_or_else(|e| e.into_inner()).clone());
        jobs.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        let dest = self.dest_dir.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for job in &mut jobs {
            if job.state == "running" || job.state == "queued" {
                continue;
            }
            if let Ok(path) = safe_gguf_path(&dest, &job.file) {
                let part = part_path(&path);
                job.on_disk = Some(path.is_file());
                if let Ok(meta) = fs::metadata(&part) {
                    job.partial_bytes = Some(meta.len());
                }
            }
        }
        jobs
    }

    pub fn forget(&self, id: &str) {
        let mut finished = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        finished.retain(|job| job.id != id);
        self.persist(&finished);
    }

    pub fn clear_finished(&self) {
        let mut finished = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        finished.clear();
        self.persist(&finished);
    }

    pub fn cancel(&self, id: &str) {
        {
            let mut queued = self.queued.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = queued.iter().position(|job| job.id == id) {
                let mut job = queued.remove(index);
                job.state = "cancelled".into();
                job.finished_at = Some(now_ms());
                self.finished.lock().unwrap_or_else(|e| e.into_inner()).insert(0, job);
                return;
            }
        }
        if let Some(flag) = self.cancels.lock().unwrap_or_else(|e| e.into_inner()).get(id) {
            flag.store(true, Ordering::SeqCst);
        }
        if let Some(job) = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
            job.state = "cancelled".into();
        }
    }

    pub fn cancel_all(&self) {
        let ids: Vec<String> = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        for id in ids {
            self.cancel(&id);
        }
        let queued: Vec<String> = self
            .queued
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|job| job.id.clone())
            .collect();
        for id in queued {
            self.cancel(&id);
        }
    }

    pub fn start(
        self: &Arc<Self>,
        app: Option<AppHandle>,
        repo: &str,
        file: &str,
        expected_bytes: u64,
    ) -> Result<DownloadJob, String> {
        validate_repo(repo)?;
        validate_hf_file(file)?;
        {
            let client = self.client.lock().unwrap_or_else(|e| e.into_inner());
            client.guard()?;
        }
        if self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|job| job.repo == repo && job.file == file)
            || self
                .queued
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|job| job.repo == repo && job.file == file)
        {
            return Err("That file is already downloading.".into());
        }
        let job = DownloadJob {
            id: uuid_v4(),
            repo: repo.to_string(),
            file: file.to_string(),
            expected_bytes,
            received_bytes: 0,
            state: "queued".into(),
            error: None,
            model_path: None,
            started_at: now_ms(),
            finished_at: None,
            partial_bytes: None,
            on_disk: None,
        };
        let busy = self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|running| running.repo == repo);
        if busy {
            self.queued.lock().unwrap_or_else(|e| e.into_inner()).push(job.clone());
            emit_job(app.as_ref(), &job);
            return Ok(job);
        }
        self.spawn(app, job)
    }

    fn spawn(
        self: &Arc<Self>,
        app: Option<AppHandle>,
        mut job: DownloadJob,
    ) -> Result<DownloadJob, String> {
        job.state = "running".into();
        job.started_at = now_ms();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(job.id.clone(), cancel.clone());
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(job.id.clone(), job.clone());
        emit_job(app.as_ref(), &job);
        let manager = Arc::clone(self);
        let started = job.clone();
        std::thread::spawn(move || {
            manager.run_job(app, started, cancel);
        });
        Ok(job)
    }

    fn run_job(
        self: Arc<Self>,
        app: Option<AppHandle>,
        mut job: DownloadJob,
        cancel: Arc<AtomicBool>,
    ) {
        let result = self.download_one(&mut job, &cancel, app.as_ref());
        let cancelled = cancel.load(Ordering::SeqCst) || job.state == "cancelled";
        match result {
            Ok(path) if !cancelled => {
                job.state = "done".into();
                job.model_path = Some(path);
                job.received_bytes = job.expected_bytes.max(job.received_bytes);
                job.error = None;
            }
            Err(_) if cancelled => {
                job.state = "cancelled".into();
                job.error = None;
            }
            Ok(_) => {
                job.state = "cancelled".into();
            }
            Err(error) => {
                job.state = "failed".into();
                job.error = Some(error);
            }
        }
        job.finished_at = Some(now_ms());
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(&job.id);
        self.cancels.lock().unwrap_or_else(|e| e.into_inner()).remove(&job.id);
        {
            let mut finished = self.finished.lock().unwrap_or_else(|e| e.into_inner());
            finished.insert(0, job.clone());
            finished.truncate(20);
            self.persist(&finished);
        }
        emit_job(app.as_ref(), &job);
        self.start_next(app, &job.repo);
    }

    fn start_next(self: &Arc<Self>, app: Option<AppHandle>, repo: &str) {
        if self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|job| job.repo == repo)
        {
            return;
        }
        let next = {
            let mut queued = self.queued.lock().unwrap_or_else(|e| e.into_inner());
            queued.iter().position(|job| job.repo == repo).map(|index| queued.remove(index))
        };
        if let Some(job) = next {
            let _ = self.spawn(app, job);
        }
    }

    fn download_one(&self, job: &mut DownloadJob, cancel: &AtomicBool, app: Option<&AppHandle>) -> Result<String, String> {
        let dest_dir = self.dest_dir.lock().unwrap_or_else(|e| e.into_inner()).clone();
        fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
        let dest = safe_gguf_path(&dest_dir, &job.file)?;
        if dest.exists() {
            let meta = fs::symlink_metadata(&dest).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                return Err("Refused to write a downloaded model through a symlink.".into());
            }
        }
        let part = part_path(&dest);
        if part.exists() {
            let meta = fs::symlink_metadata(&part).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                return Err("Refused to resume a download through a symlink.".into());
            }
        }
        let mut received = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        job.received_bytes = received;
        emit_job(app, job);

        let client = self.client.lock().unwrap_or_else(|e| e.into_inner());
        let origin = client.api_origin.clone();
        let allow_private = client.allow_private;
        let offline = client.offline.clone();
        drop(client);
        let worker = HfClient {
            api_origin: origin.clone(),
            allow_private,
            offline,
        };
        let sha = worker
            .list_files(&job.repo)
            .ok()
            .and_then(|files| files.into_iter().find(|file| file.path == job.file).and_then(|file| file.sha256));
        let url = resolve_url(&origin, &job.repo, &job.file);
        let mut file = OpenOptions::new()
            .create(true)
            .append(received > 0)
            .write(true)
            .truncate(received == 0)
            .mode(0o600)
            .open(&part)
            .map_err(|e| e.to_string())?;
        let status = worker.stream_from(&url, None, Some(received), cancel, |chunk| {
            received += chunk.len() as u64;
            if received > MAX_DOWNLOAD_BYTES {
                return Err("The download is larger than this app will keep.".into());
            }
            file.write_all(chunk).map_err(|e| e.to_string())?;
            job.received_bytes = received;
            emit_job(app, job);
            Ok(())
        })?;
        if received == 0 && status == 200 {
            return Err("Hugging Face returned an empty file.".into());
        }
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        if let Some(expected) = sha {
            let actual = sha256_file(&part)?;
            if actual != expected {
                let _ = fs::remove_file(&part);
                return Err("The download could not be verified.".into());
            }
        }
        fs::rename(&part, &dest).map_err(|e| e.to_string())?;
        Ok(dest.to_string_lossy().into_owned())
    }
}

pub fn download_dir(settings: &SettingsStore) -> PathBuf {
    if let Some(first) = settings
        .current()
        .get("modelDirs")
        .and_then(Value::as_array)
        .and_then(|rows| rows.iter().find_map(|v| v.as_str()))
    {
        return PathBuf::from(first);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join("models")
}

pub fn history_from_settings(settings: &SettingsStore) -> Vec<DownloadJob> {
    settings
        .current()
        .get("downloadHistory")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn emit_job(app: Option<&AppHandle>, job: &DownloadJob) {
    if let Some(app) = app {
        let _ = app.emit("downloads:changed", job);
    }
}

pub fn validate_repo(repo: &str) -> Result<(), String> {
    let ok = repo.len() >= 3
        && repo.len() <= 200
        && !repo.contains("..")
        && repo.chars().filter(|c| *c == '/').count() == 1
        && repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
    if ok {
        Ok(())
    } else {
        Err("expected a Hugging Face repo id like org/name".into())
    }
}

pub fn validate_hf_file(file: &str) -> Result<(), String> {
    if file.is_empty() || file.len() > 300 {
        return Err("expected a .gguf file name".into());
    }
    if file.contains("..") || file.starts_with('/') || file.contains('\\') || file.contains('\0') {
        return Err("path traversal is not allowed".into());
    }
    if !file.to_ascii_lowercase().ends_with(".gguf") {
        return Err("expected a .gguf file name".into());
    }
    if !file
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
    {
        return Err("expected a .gguf file name".into());
    }
    Ok(())
}

pub fn safe_gguf_path(dest_dir: &Path, file: &str) -> Result<PathBuf, String> {
    validate_hf_file(file)?;
    let name = Path::new(file)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "expected a .gguf file name".to_string())?;
    if name.contains("..") {
        return Err("path traversal is not allowed".into());
    }
    let dest = dest_dir.join(name);
    if dest.parent() != Some(dest_dir) {
        return Err("path traversal is not allowed".into());
    }
    Ok(dest)
}

fn part_path(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", dest.display()))
}

pub fn is_projector_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    lower.starts_with("mmproj-") || lower.starts_with("mmproj_") || lower.starts_with("mmproj.")
}

pub fn is_draft_companion_name(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let file = parts.pop().unwrap_or(path);
    let stem = file.strip_suffix(".gguf").or_else(|| file.strip_suffix(".GGUF")).unwrap_or(file);
    if draft_token(stem) || draft_quant(stem) {
        return true;
    }
    if !path.to_ascii_lowercase().ends_with(".gguf") {
        return false;
    }
    parts.iter().any(|seg| matches!(seg.to_ascii_lowercase().as_str(), "mtp" | "draft" | "drafts"))
}

fn draft_token(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    for token in ["mtp", "draft", "dflash"] {
        if lower == token {
            return true;
        }
    }
    let padded = format!("-{lower}-").replace(['.', '_'], "-");
    padded.contains("-mtp-") || padded.contains("-draft-") || padded.contains("-dflash")
}

fn draft_quant(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    lower.contains("draftq") || lower.contains("draft-q") || lower.contains("draft_q") || lower.contains("draftiq")
}

pub fn projector_for<'a>(model_file: &str, files: &'a [HfFile]) -> Option<&'a HfFile> {
    let projectors: Vec<&HfFile> = files.iter().filter(|file| file.is_projector).collect();
    if projectors.is_empty() {
        return None;
    }
    let quant = quant_of(model_file);
    if let Some(quant) = quant {
        if let Some(found) = projectors.iter().find(|file| file.path.to_ascii_lowercase().contains(&quant)) {
            return Some(*found);
        }
    }
    projectors.into_iter().min_by_key(|file| file.size)
}

fn quant_of(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    for token in upper.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if token.starts_with("IQ") || token.starts_with('Q') || matches!(token, "F16" | "BF16" | "F32") {
            return Some(token.to_ascii_lowercase());
        }
    }
    None
}

fn distinct_models(models: &[HfModel], browse: bool) -> Vec<HfModel> {
    let mut sorted = models.to_vec();
    sorted.sort_by(|a, b| b.downloads.cmp(&a.downloads).then(a.id.cmp(&b.id)));
    let mut kept = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for model in sorted {
        let key = if browse {
            model_family(&model.id, true)
        } else {
            model.id.clone()
        };
        if key.is_empty() {
            continue;
        }
        let clash = if browse {
            keys.iter().any(|have| same_family(have, &key))
        } else {
            keys.iter().any(|have| have == &key)
        };
        if clash {
            continue;
        }
        keys.push(key);
        kept.push(model);
    }
    kept
}

fn model_family(id: &str, browse: bool) -> String {
    let raw = id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase();
    let fork = [
        "uncensored",
        "abliterated",
        "heretic",
        "obliterated",
        "distill",
        "distilled",
        "imatrix",
        "mtp",
        "gsq",
        "rco",
        "nvfp4",
        "gptq",
    ];
    raw.split(|c| c == '-' || c == '_')
        .filter(|token| {
            if token.is_empty() || *token == "gguf" || *token == "ggml" {
                return false;
            }
            !(browse && fork.contains(token))
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn same_family(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (shorter, longer) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let Some(at) = longer.find(shorter) else { return false };
    let before = &longer[..at];
    let after = &longer[at + shorter.len()..];
    if !before.is_empty() && !before.ends_with('-') {
        return false;
    }
    if !after.is_empty() && !after.starts_with('-') {
        return false;
    }
    true
}

fn is_shard_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let Some(body) = name.strip_suffix(".gguf") else { return false };
    let Some(of) = body.rfind("-of-") else { return false };
    let before = &body[..of];
    let Some(dash) = before.rfind('-') else { return false };
    before[dash + 1..].len() == 5 && body[of + 4..].len() == 5
}

fn is_first_shard(path: &str) -> bool {
    path.to_ascii_lowercase().contains("-00001-of-")
}

fn lfs_sha256(item: &Value) -> Option<String> {
    let oid = item.pointer("/lfs/oid").and_then(Value::as_str)?;
    let hex = oid.strip_prefix("sha256:").unwrap_or(oid);
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn resolve_url(origin: &str, repo: &str, file: &str) -> String {
    let encoded = file
        .split('/')
        .map(urlencoding)
        .collect::<Vec<_>>()
        .join("/");
    format!("{}/{repo}/resolve/main/{encoded}", origin.trim_end_matches('/'))
}

fn urlencoding(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn join_redirect(current: &str, location: &str) -> Result<String, String> {
    if location.starts_with("http://") || location.starts_with("https://") {
        return Ok(location.to_string());
    }
    let base = url::Url::parse(current).map_err(|e| e.to_string())?;
    base.join(location).map(|url| url.to_string()).map_err(|e| e.to_string())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_digest(hasher.finalize()))
}

fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The context a repo's fit and speed are estimated at.
const CONTEXT_FOR_ESTIMATE: i64 = 4096;

/// A mixture of experts in system RAM is `hybrid`; one too large for VRAM
/// and RAM together will not load and stays `cpu`. Without a speed estimate
/// the verdict is the VRAM layer count.
fn verdict_for(offloaded: i64, total: i64, placement: &str) -> &'static str {
    match placement {
        "wont-load" => "cpu",
        "hybrid-moe" => "hybrid",
        _ if total > 0 && offloaded >= total => "full",
        _ if offloaded > 0 => "partial",
        _ => "cpu",
    }
}

/// The speed figure is for a short context. The KV cache of a long trained
/// context stays on the GPU with the attention, and on a small card it can
/// cost more than the expert weights moved to system RAM.
fn hybrid_kv_note(meta: &GgufMetadata, free_mib: f64) -> Option<String> {
    let trained = meta.context_length.filter(|n| *n >= 32_768)?;
    let mib = 1024.0 * 1024.0;
    let lead = format!("Estimate is for {CONTEXT_FOR_ESTIMATE} tokens. The trained {trained}-token context");
    let Some(kv) = kv_cache_bytes(meta, trained, "f16", "f16", None) else {
        return Some(format!("{lead} keeps its KV cache on the GPU, which can erase the hybrid speed. A shorter context or q8_0 KV keeps it."));
    };
    let kv_mib = kv / mib;
    if kv_mib < 1024.0 && kv_mib < free_mib * 0.35 {
        return None;
    }
    let q8 = kv_cache_bytes(meta, trained, "q8_0", "q8_0", None).map(|q8| format!(" ({} MiB at q8_0)", (q8 / mib).round())).unwrap_or_default();
    Some(format!("{lead} needs about {} MiB of f16 KV cache{q8}, on the GPU, which can erase the hybrid speed.", kv_mib.round()))
}

fn unknown_fit(file: &str) -> RemoteFit {
    RemoteFit {
        file: file.to_string(),
        verdict: "unknown".into(),
        total_mi_b: None,
        max_gpu_layers: None,
        note: None,
        tokens_per_second: None,
        comfort: "unknown".into(),
        moe: false,
        placement: "gpu".into(),
        speed_notes: Vec::new(),
    }
}

fn metadata_from_remote(file: &str, header: &crate::gguf::GgufHeader) -> Option<GgufMetadata> {
    let kv = &header.kv;
    let arch = kv
        .get("general.architecture")
        .and_then(GgufValue::as_str)
        .unwrap_or("unknown")
        .to_string();
    let block_count = kv.get(&format!("{arch}.block_count")).and_then(GgufValue::as_i64)?;
    let file_name = file.rsplit('/').next().unwrap_or(file).to_string();
    Some(GgufMetadata {
        path: file.to_string(),
        file_name: file_name.clone(),
        file_size: 0,
        architecture: arch.clone(),
        name: file_name,
        block_count: Some(block_count),
        context_length: kv.get(&format!("{arch}.context_length")).and_then(GgufValue::as_i64),
        embedding_length: kv.get(&format!("{arch}.embedding_length")).and_then(GgufValue::as_i64),
        head_count: kv.get(&format!("{arch}.attention.head_count")).and_then(GgufValue::as_i64),
        head_count_kv: kv.get(&format!("{arch}.attention.head_count_kv")).and_then(GgufValue::as_i64),
        quant: None,
        parameter_count: None,
        has_chat_template: false,
        vocab_size: header.array_lengths.get("tokenizer.ggml.tokens").map(|n| *n as i64),
        is_projector: false,
        feed_forward_length: kv.get(&format!("{arch}.feed_forward_length")).and_then(GgufValue::as_i64),
        key_length: kv.get(&format!("{arch}.attention.key_length")).and_then(GgufValue::as_i64),
        value_length: kv.get(&format!("{arch}.attention.value_length")).and_then(GgufValue::as_i64),
        full_attention_interval: kv.get(&format!("{arch}.full_attention_interval")).and_then(GgufValue::as_i64),
        nextn_layers: kv.get(&format!("{arch}.nextn_predict_layers")).and_then(GgufValue::as_i64),
        ssm: None,
        tokenizer_model: None,
        tokenizer_pre: None,
        expert_count: kv.get(&format!("{arch}.expert_count")).and_then(GgufValue::as_i64),
        expert_used_count: kv.get(&format!("{arch}.expert_used_count")).and_then(GgufValue::as_i64),
        expert_feed_forward_length: kv.get(&format!("{arch}.expert_feed_forward_length")).and_then(GgufValue::as_i64),
        expert_bytes_per_block: None,
        embedding_bytes: None,
        unused_bytes: None,
    })
}

/// Quants of one model share a header. The quant is dropped so
/// `RVN-Q4_K_M.gguf` and `RVN-IQ1_S.gguf` are one group, while a
/// multilingual or vision file stays separate.
fn base_model_name(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem = name
        .strip_suffix(".gguf")
        .or_else(|| name.strip_suffix(".GGUF"))
        .unwrap_or(name)
        .to_ascii_lowercase();
    let parts: Vec<&str> = stem
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|part| !part.is_empty())
        .collect();
    if !parts.iter().any(|part| is_quant_token(part)) {
        return stem;
    }
    parts
        .into_iter()
        .filter(|part| !is_quant_token(part) && *part != "ud")
        .collect::<Vec<_>>()
        .join("-")
}

/// `Q4_K_M` and `IQ1_S` are quants. `Qwen3` is not: it starts with Q but not a digit.
fn is_quant_token(part: &str) -> bool {
    let upper = part.to_ascii_uppercase();
    if matches!(upper.as_str(), "F16" | "BF16" | "F32") {
        return true;
    }
    let digits = upper.strip_prefix("IQ").or_else(|| upper.strip_prefix('Q'));
    digits.is_some_and(|tail| tail.starts_with(|c: char| c.is_ascii_digit()))
}

pub fn model_search_request(query: Option<&str>, chat_only: Option<bool>) -> (String, bool) {
    (query.unwrap_or("").to_string(), chat_only.unwrap_or(true))
}

#[allow(dead_code)]
fn _keep_hf_api() {
    let _ = HF_API;
    let _ = HashSet::<String>::new();
}

#[cfg(test)]
mod tests {
    #[test]
    fn quants_of_one_model_share_a_header_and_variants_do_not() {
        use super::base_model_name;
        assert_eq!(base_model_name("RVN-Q4_K_M.gguf"), base_model_name("RVN-IQ1_S.gguf"));
        assert_eq!(base_model_name("RVN-Q4_K_M.gguf"), "rvn");
        assert_eq!(
            base_model_name("RVN-IQ1_S-multilingual.gguf"),
            base_model_name("RVN-Q4_K_M-multilingual.gguf")
        );
        assert_ne!(base_model_name("RVN-Q4_K_M.gguf"), base_model_name("RVN-Q4_K_M-multilingual.gguf"));
        assert_ne!(base_model_name("RVN-Q4_K_M.gguf"), base_model_name("RVN-Q4_K_M-vision.gguf"));
        assert_ne!(
            base_model_name("RVN-Q4_K_M.gguf"),
            base_model_name("Qwen3.8-27B-Heretic-Q4_K_M.gguf")
        );
        assert_eq!(base_model_name("mmproj-Qwen3.8-27B-Q8_0.gguf"), "mmproj-qwen3-8-27b");
    }

    #[test]
    fn a_usable_hybrid_is_not_labelled_a_slow_partial() {
        use super::verdict_for;
        assert_eq!(verdict_for(10, 48, "hybrid-moe"), "hybrid");
        assert_eq!(verdict_for(48, 48, "wont-load"), "cpu");
        assert_eq!(verdict_for(48, 48, ""), "full");
        assert_eq!(verdict_for(10, 48, "partial"), "partial");
        assert_eq!(verdict_for(0, 48, ""), "cpu");
    }

    #[test]
    fn a_long_trained_context_warns_that_its_kv_cache_can_erase_the_hybrid_speed() {
        let mut meta = super::GgufMetadata {
            block_count: Some(48),
            embedding_length: Some(2048),
            head_count: Some(32),
            head_count_kv: Some(4),
            key_length: Some(128),
            value_length: Some(128),
            context_length: Some(262_144),
            ..Default::default()
        };
        let note = super::hybrid_kv_note(&meta, 8000.0).unwrap();
        assert!(note.contains("262144-token context") && note.contains("MiB at q8_0"), "{note}");
        meta.context_length = Some(8192);
        assert_eq!(super::hybrid_kv_note(&meta, 8000.0), None);
    }

    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-hf-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn offline_mode_blocks_search_and_listing() {
        let client = HfClient {
            api_origin: "http://127.0.0.1:9".into(),
            allow_private: true,
            offline: Arc::new(AtomicBool::new(true)),
        };
        assert!(client.search("qwen", true).unwrap_err().contains("Offline"));
        assert!(client.list_files("org/model").unwrap_err().contains("Offline"));
    }

    #[test]
    fn unsafe_filenames_and_path_traversal_are_rejected() {
        let dir = PathBuf::from("/tmp/models");
        assert!(safe_gguf_path(&dir, "../secret.gguf").is_err());
        assert!(safe_gguf_path(&dir, "/tmp/abs.gguf").is_err());
        assert!(safe_gguf_path(&dir, "foo/../../etc/passwd.gguf").is_err());
        assert!(validate_hf_file("model.gguf").is_ok());
        assert!(validate_repo("org/name").is_ok());
        assert!(validate_repo("../etc").is_err());
        let dest = safe_gguf_path(&dir, "nested/model-Q4_K_M.gguf").unwrap();
        assert_eq!(dest, dir.join("model-Q4_K_M.gguf"));
    }

    fn finished_job(id: &str) -> DownloadJob {
        DownloadJob {
            id: id.into(),
            repo: "org/model".into(),
            file: format!("{id}.gguf"),
            expected_bytes: 4,
            received_bytes: 4,
            state: "done".into(),
            error: None,
            model_path: Some(format!("/models/{id}.gguf")),
            started_at: 1,
            finished_at: Some(2),
            partial_bytes: None,
            on_disk: None,
        }
    }

    /// Download history was written through a second settings store on the
    /// same file, so the app's own store kept the old list in its cache and
    /// the next save of any setting wrote it back over the change.
    #[test]
    fn forgetting_a_download_survives_the_next_settings_change() {
        let root = temp_root("history");
        let settings = Arc::new(SettingsStore::open(root.join("settings.json")));
        settings
            .patch(&json!({ "downloadHistory": [finished_job("a"), finished_job("b")] }))
            .unwrap();
        let manager = DownloadManager::new(
            root.join("models"),
            HfClient { api_origin: "http://127.0.0.1:9".into(), allow_private: true, offline: Arc::new(AtomicBool::new(false)) },
            history_from_settings(&settings),
            Some(settings.clone()),
        );
        manager.forget("a");
        settings.patch(&json!({ "theme": "light" })).unwrap();
        let on_disk: Value = serde_json::from_str(&fs::read_to_string(root.join("settings.json")).unwrap()).unwrap();
        let ids: Vec<&str> = on_disk["downloadHistory"].as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["b"]);
        manager.clear_finished();
        settings.patch(&json!({ "theme": "dark" })).unwrap();
        let on_disk: Value = serde_json::from_str(&fs::read_to_string(root.join("settings.json")).unwrap()).unwrap();
        assert_eq!(on_disk["downloadHistory"], json!([]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_symlink_destination_is_not_followed() {
        let root = temp_root("symlink");
        let dest_dir = root.join("models");
        fs::create_dir_all(&dest_dir).unwrap();
        let outside = root.join("outside.gguf");
        fs::write(&outside, b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, dest_dir.join("model.gguf")).unwrap();
        let manager = Arc::new(DownloadManager::new(
            dest_dir,
            HfClient {
                api_origin: "http://127.0.0.1:9".into(),
                allow_private: true,
                offline: Arc::new(AtomicBool::new(false)),
            },
            Vec::new(),
            None,
        ));
        let mut job = DownloadJob {
            id: "j".into(),
            repo: "org/model".into(),
            file: "model.gguf".into(),
            expected_bytes: 4,
            received_bytes: 0,
            state: "running".into(),
            error: None,
            model_path: None,
            started_at: 1,
            finished_at: None,
            partial_bytes: None,
            on_disk: None,
        };
        let err = manager.download_one(&mut job, &AtomicBool::new(false), None).unwrap_err();
        assert!(err.contains("symlink"));
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn search_and_listing_read_a_local_hugging_face_stand_in() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("/tree/main") {
                    r#"[{"path":"model-Q4_K_M.gguf","size":12,"lfs":{"oid":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}},{"path":"model-00002-of-00002.gguf","size":4}]"#
                } else {
                    r#"[{"id":"org/Smol-GGUF","downloads":9,"likes":1,"gated":false}]"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let client = HfClient {
            api_origin: format!("http://127.0.0.1:{port}"),
            allow_private: true,
            offline: Arc::new(AtomicBool::new(false)),
        };
        let models = client.search("", true).unwrap();
        assert_eq!(models[0].id, "org/Smol-GGUF");
        let files = client.list_files("org/model").unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "model-Q4_K_M.gguf");
        assert_eq!(files[0].sha256.as_deref(), Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
    }
}
