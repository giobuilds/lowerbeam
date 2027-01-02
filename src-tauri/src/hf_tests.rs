//! Downloads against a small stand-in for Hugging Face.

use super::*;
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("lb-hf-{}", uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Hub {
    /// `org/name/path` and what it holds.
    files: Vec<(String, Vec<u8>)>,
    /// Paths listed without a digest.
    no_digest: bool,
    /// Listings fail.
    no_listing: bool,
    /// Answers every request with the whole file.
    ignores_range: bool,
    /// Sends the range that was not asked for.
    wrong_range: bool,
    /// Sends this instead of the file, with a matching length.
    serves: Option<Vec<u8>>,
    /// Hangs up after this many bytes of a file.
    cut_after: Option<usize>,
    /// Holds a file back until this is set.
    gate: Option<Arc<AtomicBool>>,
    /// Range headers of the file requests, "" when there was none.
    asked: Vec<String>,
}

fn digest(bytes: &[u8]) -> String {
    hex_digest(Sha256::digest(bytes))
}

fn answer(hub: &Mutex<Hub>, stream: TcpStream) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    let mut first = String::new();
    let mut range = String::new();
    reader.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("range:") {
            range = value.trim().to_string();
        }
    }
    let path = first.split(' ').nth(1).unwrap_or("").split('?').next().unwrap().to_string();
    let mut send = |status: &str, headers: &str, body: &[u8], length: usize| {
        let _ = stream.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\n{headers}connection: close\r\n\r\n").as_bytes());
        let _ = stream.write_all(body);
    };
    if path.starts_with("/api/") {
        let hub = hub.lock().unwrap();
        let repo = path.trim_start_matches("/api/models/").split('/').take(2).collect::<Vec<_>>().join("/");
        let body = if path.contains("/revision/") {
            json!({ "sha": "c0mm1t" })
        } else {
            Value::Array(
                hub.files
                    .iter()
                    .filter_map(|(name, bytes)| {
                        let name = name.strip_prefix(&format!("{repo}/"))?;
                        let mut item = json!({ "type": "file", "path": name, "size": bytes.len() });
                        if !hub.no_digest {
                            item["lfs"] = json!({ "oid": digest(bytes) });
                        }
                        Some(item)
                    })
                    .collect(),
            )
        };
        let status = if hub.no_listing { "500 Oops" } else { "200 OK" };
        let body = body.to_string();
        send(status, "", body.as_bytes(), body.len());
        return;
    }
    let gate = {
        let mut hub = hub.lock().unwrap();
        hub.asked.push(range.clone());
        hub.gate.clone()
    };
    while gate.as_ref().is_some_and(|open| !open.load(Ordering::SeqCst)) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let hub = hub.lock().unwrap();
    // org/name/resolve/<revision>/<path>
    let bits: Vec<&str> = path.trim_start_matches('/').splitn(5, '/').collect();
    let name = format!("{}/{}/{}", bits[0], bits[1], bits[4]);
    let Some(file) = hub.files.iter().find(|(path, _)| *path == name).map(|(_, bytes)| hub.serves.as_ref().unwrap_or(bytes)) else {
        send("404 Not Found", "", b"", 0);
        return;
    };
    let from: usize = range.strip_prefix("bytes=").and_then(|r| r.split('-').next()?.parse().ok()).unwrap_or(0);
    let (status, headers, body) = if range.is_empty() || hub.ignores_range {
        ("200 OK", String::new(), &file[..])
    } else if from >= file.len() {
        ("416 Range Not Satisfiable", String::new(), &file[..0])
    } else {
        let from = if hub.wrong_range { 0 } else { from };
        ("206 Partial Content", format!("content-range: bytes {from}-{}/{}\r\n", file.len() - 1, file.len()), &file[from..])
    };
    let sent = hub.cut_after.unwrap_or(body.len()).min(body.len());
    send(status, &headers, &body[..sent], body.len());
}

struct Bench {
    root: TempDir,
    hub: Arc<Mutex<Hub>>,
    manager: Arc<DownloadManager>,
    settings: Arc<SettingsStore>,
}

impl Bench {
    fn new(files: &[(&str, &[u8])]) -> Self {
        Self::with_history(files, json!([]))
    }

    fn with_history(files: &[(&str, &[u8])], history: Value) -> Self {
        let root = TempDir::new();
        let hub = Arc::new(Mutex::new(Hub {
            files: files.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect(),
            ..Hub::default()
        }));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let served = hub.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let hub = served.clone();
                std::thread::spawn(move || answer(&hub, stream));
            }
        });
        let settings = Arc::new(SettingsStore::open(root.0.join("settings.json")));
        settings.patch(&json!({ "downloadHistory": history })).unwrap();
        let manager = Arc::new(DownloadManager::new(
            root.0.join("models"),
            HfClient { api_origin: origin, allow_private: true, offline: Arc::new(AtomicBool::new(false)) },
            history_from_settings(&settings),
            Some(settings.clone()),
        ));
        fs::create_dir_all(root.0.join("models")).unwrap();
        Self { root, hub, manager, settings }
    }

    fn hub(&self, change: impl FnOnce(&mut Hub)) {
        change(&mut self.hub.lock().unwrap());
    }

    fn models(&self) -> PathBuf {
        self.root.0.join("models")
    }

    /// Downloads a file and returns how it went.
    fn get(&self, repo: &str, file: &str) -> DownloadJob {
        let id = self.manager.start(None, repo, file, 0).unwrap().id;
        self.wait(&id)
    }

    fn wait(&self, id: &str) -> DownloadJob {
        let started = Instant::now();
        loop {
            let job = self.manager.list().into_iter().find(|job| job.id == id);
            if let Some(job) = job.filter(|job| job.finished_at.is_some()) {
                return job;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "the download never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Leaves `bytes` of a download on disk, as a dropped connection does.
    fn cut(&self, repo: &str, file: &str, bytes: usize) -> DownloadJob {
        self.hub(|hub| hub.cut_after = Some(bytes));
        let job = self.get(repo, file);
        assert_eq!(job.state, "failed", "{job:?}");
        self.hub(|hub| {
            hub.cut_after = None;
            hub.asked.clear();
        });
        job
    }
}

fn read(job: &DownloadJob) -> Vec<u8> {
    assert_eq!(job.state, "done", "{job:?}");
    fs::read(job.model_path.as_ref().unwrap()).unwrap()
}

#[test]
fn a_dropped_download_carries_on_where_it_stopped() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    let cut = bench.cut("org/one", "m.gguf", 4);
    assert_eq!(cut.partial_bytes, Some(4));
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"abcdefgh");
    assert_eq!(bench.hub.lock().unwrap().asked, ["bytes=4-"]);
}

#[test]
fn a_server_that_ignores_the_range_does_not_double_the_start() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    bench.hub(|hub| hub.no_digest = true);
    bench.cut("org/one", "m.gguf", 4);
    bench.hub(|hub| hub.ignores_range = true);
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"abcdefgh");
    bench.hub(|hub| {
        hub.no_digest = false;
        hub.files[0].1 = b"12345678".to_vec();
    });
    fs::remove_dir_all(bench.models()).unwrap();
    bench.cut("org/one", "m.gguf", 4);
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"12345678");
}

#[test]
fn a_range_that_was_not_asked_for_is_not_appended() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    bench.cut("org/one", "m.gguf", 4);
    bench.hub(|hub| hub.wrong_range = true);
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"abcdefgh");
}

#[test]
fn a_file_of_the_wrong_length_or_content_is_not_kept() {
    for (served, no_digest) in [(&b"abcd"[..], true), (b"abcdefghij", true), (b"abcdefgX", false)] {
        let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
        bench.hub(|hub| {
            hub.no_digest = no_digest;
            hub.serves = Some(served.to_vec());
        });
        let job = bench.get("org/one", "m.gguf");
        assert_eq!(job.state, "failed", "{job:?}");
        assert!(crate::models::scan_models(&[bench.models()]).is_empty());
        bench.hub(|hub| hub.serves = None);
        assert_eq!(read(&bench.get("org/one", "m.gguf")), b"abcdefgh");
    }
}

#[test]
fn a_download_that_cannot_be_checked_does_not_go_ahead() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    bench.hub(|hub| hub.no_listing = true);
    assert_eq!(bench.get("org/one", "m.gguf").state, "failed");
    assert!(bench.hub.lock().unwrap().asked.is_empty());
}

#[test]
fn files_of_the_same_name_are_kept_apart() {
    let bench = Bench::new(&[
        ("org/one/mmproj-F16.gguf", b"first"),
        ("org/two/mmproj-F16.gguf", b"second"),
        ("org/two/Q4/m.gguf", b"small"),
        ("org/two/Q8/m.gguf", b"larger"),
    ]);
    let jobs = [
        bench.get("org/one", "mmproj-F16.gguf"),
        bench.get("org/two", "mmproj-F16.gguf"),
        bench.get("org/two", "Q4/m.gguf"),
        bench.get("org/two", "Q8/m.gguf"),
    ];
    assert_eq!(jobs.each_ref().map(read), [&b"first"[..], b"second", b"small", b"larger"]);
}

#[test]
fn a_partial_file_of_another_version_is_not_carried_on() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    bench.cut("org/one", "m.gguf", 4);
    bench.hub(|hub| hub.files[0].1 = b"12345678".to_vec());
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"12345678");
    let left = fs::read_dir(bench.models().join("org/one")).unwrap().count();
    assert_eq!(left, 1, "the old partial file is still there");
}

#[test]
fn a_different_file_in_the_way_is_left_alone() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    let job = bench.get("org/one", "m.gguf");
    let path = PathBuf::from(job.model_path.unwrap());
    fs::write(&path, b"mine").unwrap();
    let again = bench.get("org/one", "m.gguf");
    assert_eq!(again.state, "failed");
    assert!(again.error.unwrap().contains(path.to_str().unwrap()));
    assert_eq!(fs::read(&path).unwrap(), b"mine");
}

#[test]
fn a_symlink_is_not_written_through() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    let cut = bench.cut("org/one", "m.gguf", 4);
    let outside = bench.root.0.join("outside");
    for link in [&cut.files[0], &cut.partial_files[0]] {
        fs::write(&outside, b"mine").unwrap();
        let _ = fs::remove_file(link);
        crate::perms::symlink(&outside, link).unwrap();
        let job = bench.get("org/one", "m.gguf");
        assert!(job.error.as_ref().is_some_and(|e| e.contains("symlink")), "{job:?}");
        assert_eq!(fs::read(&outside).unwrap(), b"mine");
        fs::remove_file(link).unwrap();
    }
}

#[test]
fn a_file_that_is_already_there_is_not_fetched_again() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh")]);
    let first = bench.get("org/one", "m.gguf");
    bench.manager.set_dest(bench.root.0.join("elsewhere"));
    let again = bench.get("org/one", "m.gguf");
    assert_eq!(read(&again), b"abcdefgh");
    assert_eq!(again.model_path, first.model_path);
    assert_eq!(bench.hub.lock().unwrap().asked.len(), 1);
}

const SPLIT: [(&str, &[u8]); 3] = [
    ("org/big/Q4/m-00001-of-00003.gguf", b"one"),
    ("org/big/Q4/m-00002-of-00003.gguf", b"two!"),
    ("org/big/Q4/m-00003-of-00003.gguf", b"three"),
];

#[test]
fn a_split_model_is_downloaded_whole() {
    let bench = Bench::new(&SPLIT);
    let client = bench.manager.client.lock().unwrap().api_origin.clone();
    let client = HfClient { api_origin: client, allow_private: true, offline: Arc::new(AtomicBool::new(false)) };
    let files = client.list_files("org/big").unwrap();
    assert_eq!((files.len(), files[0].size), (1, 12));

    let job = bench.get("org/big", &files[0].path);
    assert_eq!(read(&job), b"one");
    assert_eq!((job.expected_bytes, job.received_bytes, job.on_disk), (12, 12, Some(true)));
    let first = PathBuf::from(job.model_path.as_ref().unwrap());
    assert_eq!(crate::gguf::split_shard_total(&first), Some(12));

    fs::remove_file(first.with_file_name("m-00002-of-00003.gguf")).unwrap();
    assert_eq!(bench.manager.list()[0].on_disk, Some(false));
    bench.hub(|hub| hub.asked.clear());
    assert_eq!(read(&bench.get("org/big", &files[0].path)), b"one");
    assert_eq!(bench.hub.lock().unwrap().asked.len(), 1, "only the missing part is fetched");
}

#[test]
fn an_unfinished_split_model_is_not_in_the_library() {
    let bench = Bench::new(&SPLIT);
    let job = bench.cut("org/big", "Q4/m-00001-of-00003.gguf", 4);
    // Two parts arrived whole and four bytes of the third.
    assert_eq!(job.partial_bytes, Some(11));
    assert!(crate::models::scan_models(&[bench.models()]).is_empty());
    assert_eq!(read(&bench.get("org/big", "Q4/m-00001-of-00003.gguf")), b"one");
    assert_eq!(bench.hub.lock().unwrap().asked, ["bytes=4-"]);
}

#[test]
fn a_split_model_with_a_part_missing_is_not_offered() {
    let bench = Bench::new(&SPLIT[..2]);
    assert_eq!(bench.get("org/big", "Q4/m-00001-of-00003.gguf").state, "failed");
    assert!(bench.hub.lock().unwrap().asked.is_empty());
}

#[test]
fn changing_the_download_folder_does_not_lose_earlier_downloads() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh"), ("org/one/n.gguf", b"12345678")]);
    let done = bench.get("org/one", "m.gguf");
    bench.cut("org/one", "n.gguf", 4);
    bench.manager.set_dest(bench.root.0.join("elsewhere"));
    let find = |file: &str| bench.manager.list().into_iter().find(|job| job.file == file).unwrap();
    assert_eq!(find("m.gguf").on_disk, Some(true));
    assert_eq!((find("n.gguf").on_disk, find("n.gguf").partial_bytes), (Some(false), Some(4)));
    // The same after a restart, from what was saved.
    let saved = history_from_settings(&bench.settings);
    assert!(saved.iter().any(|job| job.model_path == done.model_path));
    assert_eq!(read(&bench.get("org/one", "n.gguf")), b"12345678");
    assert_eq!(bench.hub.lock().unwrap().asked, ["bytes=4-"]);
}

/// Before 0.21 every file went straight into the download folder.
fn old_entry(id: &str, repo: &str, state: &str, path: Option<&Path>) -> Value {
    json!({
        "id": id, "repo": repo, "file": "m.gguf", "expectedBytes": 8, "receivedBytes": 4, "state": state,
        "error": null, "modelPath": path, "startedAt": 1, "finishedAt": 2
    })
}

#[test]
fn a_partial_file_from_an_older_version_is_carried_on() {
    let bench = Bench::with_history(&[("org/one/m.gguf", b"abcdefgh")], json!([old_entry("a", "org/one", "cancelled", None)]));
    fs::write(bench.models().join("m.gguf.part"), b"abcd").unwrap();
    assert_eq!(bench.manager.list()[0].partial_bytes, Some(4));
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"abcdefgh");
    assert_eq!(bench.hub.lock().unwrap().asked, ["bytes=4-"]);
    assert!(!bench.models().join("m.gguf.part").exists());
}

#[test]
fn an_old_partial_file_two_downloads_could_own_is_not_carried_on() {
    let bench = Bench::with_history(
        &[("org/one/m.gguf", b"abcdefgh")],
        json!([old_entry("a", "org/one", "cancelled", None), old_entry("b", "org/two", "failed", None)]),
    );
    fs::write(bench.models().join("m.gguf.part"), b"abcd").unwrap();
    assert_eq!(read(&bench.get("org/one", "m.gguf")), b"abcdefgh");
    assert_eq!(bench.hub.lock().unwrap().asked, [""]);
}

#[test]
fn a_file_is_only_downloaded_once_at_a_time() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh"), ("org/one/n.gguf", b"12345678")]);
    let gate = Arc::new(AtomicBool::new(false));
    bench.hub(|hub| hub.gate = Some(gate.clone()));
    let started: Vec<_> = std::thread::scope(|scope| {
        let asked: Vec<_> = (0..8).map(|_| scope.spawn(|| bench.manager.start(None, "org/one", "m.gguf", 8))).collect();
        asked.into_iter().filter_map(|job| job.join().unwrap().ok()).collect()
    });
    assert_eq!(started.len(), 1);
    let queued = bench.manager.start(None, "org/one", "n.gguf", 8).unwrap();
    assert_eq!(queued.state, "queued");
    gate.store(true, Ordering::SeqCst);
    assert_eq!(read(&bench.wait(&started[0].id)), b"abcdefgh");
    assert_eq!(read(&bench.wait(&queued.id)), b"12345678");
}

#[test]
fn a_cancelled_download_keeps_what_arrived_and_is_saved() {
    let bench = Bench::new(&[("org/one/m.gguf", b"abcdefgh"), ("org/one/n.gguf", b"12345678")]);
    let gate = Arc::new(AtomicBool::new(false));
    bench.hub(|hub| hub.gate = Some(gate.clone()));
    let running = bench.manager.start(None, "org/one", "m.gguf", 8).unwrap();
    let queued = bench.manager.start(None, "org/one", "n.gguf", 8).unwrap();
    bench.manager.cancel(&queued.id);
    assert!(history_from_settings(&bench.settings).iter().any(|job| job.id == queued.id));
    bench.manager.cancel(&running.id);
    gate.store(true, Ordering::SeqCst);
    assert_eq!(bench.wait(&running.id).state, "cancelled");
}

/// The start of a model file, with a text of this length before its numbers.
fn model_file(text: usize) -> Vec<u8> {
    use crate::gguf::{fixture_gguf, FixtureKv};
    let text: &'static str = Box::leak("x".repeat(text).into_boxed_str());
    let kv = [
        ("general.architecture", FixtureKv::Str("qwen3")),
        ("general.license", FixtureKv::Str(text)),
        ("qwen3.block_count", FixtureKv::U32(36)),
        ("qwen3.context_length", FixtureKv::U32(40960)),
        ("qwen3.embedding_length", FixtureKv::U32(2560)),
        ("qwen3.attention.head_count", FixtureKv::U32(20)),
    ];
    fixture_gguf(&kv, &[]).0
}

fn room(vram_mib: Option<f64>, ram_gb: f64) -> Option<Room> {
    Some(Room { vram_mib, ram_bytes: ram_gb * 1e9, profile: ComputeProfile::Modern })
}

#[test]
fn a_look_reads_the_start_of_one_file_of_the_model_a_repository_is_about() {
    let (small, large) = (model_file(10), model_file(900));
    let bench = Bench::new(&[
        ("org/m/imatrix.gguf", b"not a model"),
        ("org/m/mmproj-m-F16.gguf", b"eyes"),
        ("org/m/m-Q4_K_M.gguf", &small),
        ("org/m/m-Q8_0.gguf", &large),
        ("org/m/m-Q8_0-mtp.gguf", b"draft"),
    ]);
    let client = HfClient { api_origin: bench.manager.client.lock().unwrap().api_origin.clone(), allow_private: true, offline: Arc::new(AtomicBool::new(false)) };
    let look = client.look("org/m", room(Some(8000.0), 16.0), None).unwrap();
    assert_eq!(look.files.len(), 5);
    let fits: Vec<(&str, &str)> = look.fits.iter().map(|fit| (fit.file.as_str(), fit.verdict.as_str())).collect();
    assert_eq!(fits, [("m-Q4_K_M.gguf", "full"), ("m-Q8_0.gguf", "full")]);
    assert_eq!(bench.hub.lock().unwrap().asked, ["bytes=0-65535"]);
    // Without a llama.cpp nothing is claimed, and the size is still known.
    let blind = client.look("org/m", None, None).unwrap();
    assert!(blind.fits.iter().all(|fit| fit.verdict == "unknown") && blind.files.iter().any(|file| file.size > 0));
}

#[test]
fn a_look_goes_past_files_that_are_no_model_and_past_a_long_text() {
    let long = model_file(70_000);
    let bench = Bench::new(&[("org/a/adapter-of-mine.gguf", b"GGUF, but not one"), ("org/b/b.gguf", &long)]);
    let client = HfClient { api_origin: bench.manager.client.lock().unwrap().api_origin.clone(), allow_private: true, offline: Arc::new(AtomicBool::new(false)) };
    let other = client.look("org/a", room(Some(8000.0), 16.0), None).unwrap().fits;
    assert_eq!((other.len(), other[0].verdict.as_str()), (1, "unknown"));
    bench.hub(|hub| hub.asked.clear());
    assert_eq!(client.look("org/b", room(Some(8000.0), 16.0), None).unwrap().fits[0].verdict, "full");
    assert_eq!(bench.hub.lock().unwrap().asked, ["bytes=0-65535", "bytes=0-1048575"]);
}

#[test]
fn what_fits_is_said_without_a_measured_speed_and_without_a_graphics_card() {
    let dense = GgufMetadata {
        block_count: Some(36),
        embedding_length: Some(2560),
        head_count: Some(20),
        context_length: Some(40960),
        feed_forward_length: Some(9728),
        ..Default::default()
    };
    let experts = GgufMetadata { expert_count: Some(128), expert_used_count: Some(8), expert_feed_forward_length: Some(768), ..dense.clone() };
    let fit = |shape: &GgufMetadata, gb: f64, room: Option<Room>| {
        let file = HfFile { path: "m-Q4_K_M.gguf".into(), size: (gb * 1e9) as u64, shard: false, is_projector: false, is_draft: false, parts: Vec::new() };
        let fit = fit_of(&file, shape, room.unwrap(), None);
        assert_eq!(fit.tokens_per_second, None);
        (fit.verdict, fit.placement)
    };
    let says = |verdict: &str, placement: &str| (verdict.to_string(), placement.to_string());
    let card = || room(Some(8000.0), 32.0);
    assert_eq!(fit(&dense, 5.0, card()), says("full", "gpu"));
    assert_eq!(fit(&dense, 18.0, card()), says("partial", "partial"));
    assert_eq!(fit(&experts, 18.0, card()), says("hybrid", "hybrid-moe"));
    assert_eq!(fit(&experts, 60.0, card()), says("cpu", "wont-load"));
    assert_eq!(fit(&dense, 5.0, room(None, 16.0)), says("memory", "cpu"));
    assert_eq!(fit(&dense, 12.0, room(None, 16.0)), says("cpu", "wont-load"));
}
