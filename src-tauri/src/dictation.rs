//! Dictation: writes down what is said into the microphone.
//!
//! The speech model runs in the llama.cpp the app already has, in a server of
//! its own beside the chat's. It runs on the processor, which writes faster
//! than people talk, so the graphics memory stays with the chat's model. It
//! starts when someone begins to talk, and ends some minutes after they stop.
//!
//! What the microphone hears is kept in memory until it is written down, and
//! nowhere else. It is cut at pauses and goes to that server piece by piece, so
//! the text follows while someone is still talking.

use crate::hf::{DownloadManager, HfClient};
use crate::local::{http_post, probe_health};
use crate::network::{NetReason, NetworkGate};
use crate::platform::microphone::Microphone;
use crate::process::{kill_group, spawn_group, Listing, HELPERS, SIGKILL};
use crate::supervisor::{new_key, pick_free_port};
use crate::types::BinaryInfo;
use serde::Serialize;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const NAME: &str = "Qwen3-ASR 0.6B";
const REPO: &str = "ggml-org/Qwen3-ASR-0.6B-GGUF";
/// The model and what turns sound into its input, with their sizes in bytes.
const FILES: [(&str, u64); 2] = [("Qwen3-ASR-0.6B-Q8_0.gguf", 804_749_536), ("mmproj-Qwen3-ASR-0.6B-Q8_0.gguf", 214_392_544)];

/// Samples a second, in one channel: what the model was made for.
pub const RATE: usize = 16_000;

/// Room for the longest piece and its text.
const CONTEXT: &str = "2048";
const LOADING: Duration = Duration::from_secs(120);
const WRITING: Duration = Duration::from_secs(180);
const OPENING: Duration = Duration::from_secs(10);
/// How long the speech model stays loaded after the last word.
const KEEP: Duration = Duration::from_secs(5 * 60);
/// Nobody has said anything for this long: the microphone was forgotten.
const FORGOTTEN: usize = 60 * RATE;

/// Where sound comes from.
pub trait Hears {
    /// What came in since the last time. Waits for about a tenth of a second of it.
    fn read(&mut self) -> Result<Vec<i16>, String>;
}

impl Hears for Microphone {
    fn read(&mut self) -> Result<Vec<i16>, String> {
        Microphone::read(self)
    }
}

/// A recording in place of the microphone, for the tests of the app: 16-bit
/// samples at `RATE` in one channel, heard as fast as they were spoken.
struct Recording(std::vec::IntoIter<i16>);

impl Hears for Recording {
    fn read(&mut self) -> Result<Vec<i16>, String> {
        thread::sleep(Duration::from_millis(100));
        let mut heard: Vec<i16> = self.0.by_ref().take(RATE / 10).collect();
        heard.resize(RATE / 10, 0);
        Ok(heard)
    }
}

type Open = fn() -> Result<Box<dyn Hears>, String>;

fn microphone() -> Result<Box<dyn Hears>, String> {
    if let Some(path) = std::env::var_os("LOWERBEAM_TEST_MICROPHONE") {
        let raw = std::fs::read(path).map_err(|e| e.to_string())?;
        let samples: Vec<i16> = raw.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect();
        return Ok(Box::new(Recording(samples.into_iter())));
    }
    Ok(Box::new(Microphone::open()?))
}

/// What the window shows of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub model: &'static str,
    /// The speech model is on this computer.
    pub ready: bool,
    pub downloading: bool,
    pub size: u64,
    pub received: u64,
    /// Counts the dictations, so that what is said of one is not taken for another.
    pub talk: u64,
    pub phase: Phase,
    /// How loud it is now, from 0 to 1.
    pub level: f32,
    pub seconds: u64,
    /// Why the last download or dictation ended early.
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Listening,
    /// The microphone is off, and the last of it is being written down.
    Writing,
}

#[derive(Clone, Debug)]
pub enum Event {
    Changed(View),
    Text(String),
}

/// One dictation, from the click to the last word.
#[derive(Default)]
struct Talk {
    stopped: AtomicBool,
    /// What is not written down yet is not wanted any more.
    dropped: AtomicBool,
    closed: AtomicBool,
    level: AtomicU32,
    heard: AtomicUsize,
}

impl Talk {
    fn is(flag: &AtomicBool) -> bool {
        flag.load(Ordering::SeqCst)
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    fn drop_rest(&self) {
        self.dropped.store(true, Ordering::SeqCst);
        self.stop();
    }
}

struct State {
    talks: u64,
    talk: Option<Arc<Talk>>,
    server: Option<Arc<Server>>,
    used: Instant,
    error: Option<String>,
}

pub struct Dictation {
    dir: PathBuf,
    downloads: Arc<DownloadManager>,
    state: Mutex<State>,
    open: Open,
    keep: Duration,
    /// Held while the window is told, so it hears of the changes in their order.
    telling: Mutex<()>,
    tell: Box<dyn Fn(Event) + Send + Sync>,
}

impl Dictation {
    /// `dir` is the speech model's own folder, so it is not among the models to chat with.
    pub fn new(dir: PathBuf, offline: Arc<AtomicBool>, tell: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self::with(dir, HfClient::production(offline), microphone, KEEP, tell)
    }

    fn with(dir: PathBuf, client: HfClient, open: Open, keep: Duration, tell: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self {
            downloads: Arc::new(DownloadManager::new(dir.clone(), client, Vec::new(), None)),
            dir,
            state: Mutex::new(State { talks: 0, talk: None, server: None, used: Instant::now(), error: None }),
            open,
            keep,
            telling: Mutex::new(()),
            tell: Box::new(tell),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.join(REPO).join(file)
    }

    /// The model and its other half, once both are here. A file only gets its
    /// name when all of it has arrived and its checksum was right.
    fn files(&self) -> Option<[PathBuf; 2]> {
        let files = FILES.map(|(file, _)| self.path(file));
        files.iter().all(|path| path.is_file()).then_some(files)
    }

    pub fn view(&self) -> View {
        let ready = self.files().is_some();
        let jobs = if ready { Vec::new() } else { self.downloads.list() };
        let received = |(file, size): (&str, u64)| {
            if self.path(file).is_file() {
                return size;
            }
            jobs.iter().find(|job| job.file == file).map_or(0, |job| job.partial_bytes.unwrap_or(job.received_bytes).min(size))
        };
        let state = self.state();
        let talk = state.talk.as_deref();
        View {
            model: NAME,
            ready,
            downloading: jobs.iter().any(|job| matches!(job.state.as_str(), "running" | "queued")),
            size: FILES.iter().map(|(_, size)| size).sum(),
            received: FILES.into_iter().map(received).sum(),
            talk: state.talks,
            phase: match talk {
                None => Phase::Idle,
                Some(talk) if Talk::is(&talk.closed) => Phase::Writing,
                Some(_) => Phase::Listening,
            },
            level: talk.map_or(0.0, |talk| f32::from_bits(talk.level.load(Ordering::SeqCst))),
            seconds: talk.map_or(0, |talk| (talk.heard.load(Ordering::SeqCst) / RATE) as u64),
            error: state.error.clone(),
        }
    }

    fn changed(&self) {
        let _order = self.telling.lock().unwrap_or_else(|e| e.into_inner());
        (self.tell)(Event::Changed(self.view()));
    }

    // ------------------------------------------------------------ the model

    /// Fetches what is missing of the speech model. `changed` is told how far it is.
    pub fn download(self: &Arc<Self>, network: &Arc<NetworkGate>) -> Result<View, String> {
        if network.is_offline() {
            return Err(crate::network::OFFLINE_MESSAGE.into());
        }
        let now = self.view();
        if now.ready || now.downloading {
            return Ok(now);
        }
        self.state().error = None;
        self.downloads.clear_finished();
        for (file, size) in FILES.into_iter().filter(|(file, _)| !self.path(file).is_file()) {
            self.downloads.start(None, REPO, file, size)?;
        }
        let (me, network) = (self.clone(), network.clone());
        thread::spawn(move || {
            let _badge = network.hold(NetReason::Models);
            while me.view().downloading {
                me.changed();
                thread::sleep(Duration::from_millis(250));
            }
            let failed = me.downloads.list().into_iter().find(|job| job.state == "failed").and_then(|job| job.error);
            me.state().error = failed;
            me.changed();
        });
        Ok(self.view())
    }

    pub fn cancel_download(&self) {
        self.downloads.cancel_all();
    }

    pub fn set_offline(&self, offline: bool) {
        self.downloads.set_offline(offline);
    }

    /// Deletes the speech model from this computer.
    pub fn remove(&self) -> Result<View, String> {
        let server = {
            let mut state = self.state();
            if state.talk.is_some() {
                return Err("Stop dictating first.".into());
            }
            state.error = None;
            state.server.take()
        };
        // Windows keeps a file that a program has open.
        drop(server);
        self.downloads.cancel_all();
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("Could not delete {}: {e}", self.dir.display())),
            _ => self.downloads.clear_finished(),
        }
        Ok(self.view())
    }

    // -------------------------------------------------------------- talking

    /// Turns the microphone on. What it hears comes as `Event::Text`.
    pub fn start(self: &Arc<Self>, binary: BinaryInfo) -> Result<View, String> {
        if binary.path.is_empty() {
            return Err("Dictation needs llama.cpp. Choose one under Models first.".into());
        }
        let files = self.files().ok_or("Dictation needs its speech model first.")?;
        let talk = Arc::new(Talk::default());
        {
            let mut state = self.state();
            if state.talk.is_some() {
                return Err("Lowerbeam is listening already.".into());
            }
            state.talks += 1;
            state.talk = Some(talk.clone());
            state.error = None;
        }
        let (opened, open) = mpsc::channel();
        let (pieces, to_write) = mpsc::channel();
        let (me, its) = (self.clone(), talk.clone());
        thread::spawn(move || me.listen(&its, &opened, &pieces));
        let refused = match open.recv_timeout(OPENING) {
            Ok(Ok(())) => None,
            Ok(Err(why)) => Some(why),
            Err(_) => Some("The microphone does not answer.".to_string()),
        };
        if let Some(why) = refused {
            talk.drop_rest();
            self.over(&talk, None);
            return Err(why);
        }
        let me = self.clone();
        thread::spawn(move || {
            let written = me.write(&talk, &binary, &files, to_write);
            // Nobody writes down what is said from here on.
            talk.stop();
            me.over(&talk, written.err());
        });
        Ok(self.view())
    }

    /// Turns the microphone off, and writes the rest down.
    pub fn stop(&self) {
        if let Some(talk) = &self.state().talk {
            talk.stop();
        }
    }

    /// Turns the microphone off, and forgets what is not written down yet.
    pub fn cancel(&self) {
        if let Some(talk) = &self.state().talk {
            talk.drop_rest();
        }
    }

    /// The app is closing.
    pub fn shutdown(&self) {
        self.cancel();
        let server = self.state().server.take();
        drop(server);
    }

    fn over(&self, talk: &Arc<Talk>, error: Option<String>) {
        {
            let mut state = self.state();
            if !state.talk.as_ref().is_some_and(|current| Arc::ptr_eq(current, talk)) {
                return;
            }
            state.talk = None;
            state.used = Instant::now();
            state.error = error.filter(|_| !Talk::is(&talk.dropped)).or(state.error.take());
        }
        self.changed();
    }

    fn listen(&self, talk: &Talk, opened: &mpsc::Sender<Result<(), String>>, pieces: &mpsc::Sender<Vec<i16>>) {
        let mut microphone = match (self.open)() {
            Ok(microphone) => microphone,
            Err(why) => {
                let _ = opened.send(Err(why));
                return;
            }
        };
        let _ = opened.send(Ok(()));
        let mut cutter = Cutter::default();
        loop {
            // Looked at before the reading: what was said up to the click counts.
            let last = Talk::is(&talk.stopped);
            match microphone.read() {
                Ok(heard) => {
                    talk.level.store(level(&heard).to_bits(), Ordering::SeqCst);
                    talk.heard.fetch_add(heard.len(), Ordering::SeqCst);
                    if let Some(piece) = cutter.add(&heard) {
                        let _ = pieces.send(piece);
                    }
                }
                Err(why) => {
                    self.state().error = Some(why);
                    break;
                }
            }
            if last {
                break;
            }
            self.changed();
        }
        drop(microphone);
        talk.level.store(0, Ordering::SeqCst);
        talk.closed.store(true, Ordering::SeqCst);
        self.changed();
        if let Some(piece) = cutter.rest() {
            let _ = pieces.send(piece);
        }
    }

    /// Writes down piece after piece, until the microphone is off and none is left.
    fn write(self: &Arc<Self>, talk: &Talk, binary: &BinaryInfo, files: &[PathBuf; 2], pieces: mpsc::Receiver<Vec<i16>>) -> Result<(), String> {
        let server = self.server(binary, files, &|| Talk::is(&talk.dropped))?;
        let mut silent = 0;
        for piece in pieces {
            if Talk::is(&talk.dropped) {
                break;
            }
            let text = server.write_down(&piece)?;
            silent = if text.is_empty() { silent + piece.len() } else { 0 };
            if silent >= FORGOTTEN {
                talk.stop();
            }
            if !text.is_empty() && !Talk::is(&talk.dropped) {
                (self.tell)(Event::Text(text));
            }
        }
        Ok(())
    }

    /// The speech model, loaded: the one that is still there, or a new one.
    fn server(self: &Arc<Self>, binary: &BinaryInfo, files: &[PathBuf; 2], given_up: &dyn Fn() -> bool) -> Result<Arc<Server>, String> {
        let before = self.state().server.take();
        let server = match before.filter(|server| server.program == binary.path && server.is_running()) {
            Some(server) => server,
            None => {
                let server = Arc::new(Server::start(binary, files, given_up)?);
                self.end_when_idle(&server);
                server
            }
        };
        self.state().server = Some(server.clone());
        Ok(server)
    }

    fn end_when_idle(self: &Arc<Self>, server: &Arc<Server>) {
        let (me, its) = (Arc::downgrade(self), Arc::downgrade(server));
        let look = self.keep.min(Duration::from_secs(15));
        thread::spawn(move || loop {
            thread::sleep(look);
            let (Some(me), Some(its)) = (me.upgrade(), its.upgrade()) else { return };
            let mut state = me.state();
            let current = state.server.as_ref().is_some_and(|server| Arc::ptr_eq(server, &its));
            if current && state.talk.is_none() && state.used.elapsed() >= me.keep {
                let ended = state.server.take();
                drop(state);
                drop(ended);
                return;
            }
        });
    }
}

// ------------------------------------------------------------------ the server

/// A llama.cpp with the speech model in it. It ends when nothing holds it.
struct Server {
    program: String,
    base: String,
    key: String,
    child: Mutex<Child>,
    _listing: Listing<'static>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let child = self.child.get_mut().unwrap_or_else(|e| e.into_inner());
        kill_group(child.id(), SIGKILL);
        let _ = child.wait();
    }
}

fn server_args(binary: &BinaryInfo, [model, projector]: &[PathBuf; 2], port: u16) -> Vec<String> {
    let mut args = binary.argv_prefix.clone();
    let path = |path: &Path| path.to_string_lossy().into_owned();
    args.extend(["--model".into(), path(model), "--mmproj".into(), path(projector)]);
    args.extend(["--host", "127.0.0.1", "--port"].map(String::from));
    args.push(port.to_string());
    args.extend(["--parallel", "1", "--ctx-size", CONTEXT, "--gpu-layers", "0", "--no-mmproj-offload"].map(String::from));
    args
}

impl Server {
    fn start(binary: &BinaryInfo, files: &[PathBuf; 2], given_up: &dyn Fn() -> bool) -> Result<Self, String> {
        let port = pick_free_port()?;
        // Shown no graphics, so none of its memory is taken from the chat's model.
        let binary = BinaryInfo { processor_only: true, ..binary.clone() };
        let key = new_key()?;
        let mut cmd = crate::graphics::command(&binary, &binary.path);
        cmd.args(server_args(&binary, files, port)).env("LLAMA_API_KEY", &key);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = spawn_group(&mut cmd).map_err(|e| format!("Could not start llama.cpp: {e}"))?;
        let stderr = child.stderr.take();
        let server = Self {
            program: binary.path,
            base: format!("http://127.0.0.1:{port}"),
            key,
            _listing: HELPERS.list(&child),
            child: Mutex::new(child),
        };
        let last = Arc::new(Mutex::new(String::new()));
        let its = last.clone();
        let reading = thread::spawn(move || {
            for line in stderr.into_iter().flat_map(|stderr| BufReader::new(stderr).lines().map_while(Result::ok)) {
                if !line.trim().is_empty() {
                    *its.lock().unwrap_or_else(|e| e.into_inner()) = line;
                }
            }
        });
        let started = Instant::now();
        while !probe_health(&server.base) {
            if given_up() {
                return Err("Stopped.".into());
            }
            if !server.is_running() {
                let _ = reading.join();
                let said = last.lock().unwrap_or_else(|e| e.into_inner()).clone();
                return Err(format!("This llama.cpp could not load the speech model. {said}").trim().to_string());
            }
            if started.elapsed() > LOADING {
                return Err("The speech model took too long to load.".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(server)
    }

    fn is_running(&self) -> bool {
        matches!(self.child.lock().unwrap_or_else(|e| e.into_inner()).try_wait(), Ok(None))
    }

    /// The words in a piece of sound. Empty when there are none.
    fn write_down(&self, piece: &[i16]) -> Result<String, String> {
        let boundary = format!("lowerbeam-{}", crate::conversations::uuid_v4());
        let kind = format!("multipart/form-data; boundary={boundary}");
        let (status, answer) = http_post(&self.base, "/v1/audio/transcriptions", Some(&self.key), &kind, &form(&boundary, &wav(piece)), WRITING)?;
        if !(200..300).contains(&status) {
            return Err(format!("llama.cpp could not write down what was said (HTTP {status})."));
        }
        let answer: Value = serde_json::from_str(&answer).map_err(|_| "llama.cpp answered with something else than text.".to_string())?;
        Ok(words(answer["text"].as_str().unwrap_or_default()))
    }
}

fn form(boundary: &str, sound: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(sound.len() + 512);
    for (name, value) in [("model", "speech"), ("response_format", "json")] {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
    body.extend(sound);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    body
}

/// A WAV file of 16-bit samples in one channel.
fn wav(samples: &[i16]) -> Vec<u8> {
    let bytes = (samples.len() * 2) as u32;
    let rate = RATE as u32;
    let mut file = Vec::with_capacity(samples.len() * 2 + 44);
    file.extend(b"RIFF");
    file.extend((36 + bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(rate.to_le_bytes());
    file.extend((rate * 2).to_le_bytes());
    file.extend(2u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(bytes.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

/// Only what was said. The model names the language first, and a llama.cpp that
/// does not know the model well passes that on: `language English<asr_text>Hello.`
fn words(text: &str) -> String {
    text.rsplit("<asr_text>").next().unwrap_or(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------------- the sound

/// Loudness is measured over this many samples: 20 ms.
const FRAME: usize = RATE / 50;
/// In frames. The more of a sentence the model hears, the better it writes, so
/// a piece is not cut before it is this long…
const SHORTEST: usize = 6 * 50;
/// …and then at the first pause of this length…
const PAUSE: usize = 30;
/// …or, where nobody pauses, at the quietest moment of its last ten seconds.
const LONGEST: usize = 25 * 50;
const LAST: usize = 10 * 50;
const MOMENT: usize = 15;
/// A pause is this much quieter than the voice.
const QUIET: f32 = 0.15;

fn loudness(samples: &[i16]) -> f32 {
    let sum: f64 = samples.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum();
    (sum / samples.len().max(1) as f64).sqrt() as f32
}

/// Loudness for the eye, from 0 to 1: a whisper moves it, a shout fills it.
fn level(samples: &[i16]) -> f32 {
    let decibels = 20.0 * (loudness(samples).max(1.0) / 32768.0).log10();
    ((decibels + 60.0) / 50.0).clamp(0.0, 1.0)
}

/// Cuts what is said into pieces where nobody is speaking.
#[derive(Default)]
struct Cutter {
    heard: Vec<i16>,
    /// The loudness of each whole frame in it.
    levels: Vec<f32>,
}

impl Cutter {
    /// Takes more sound, and gives the piece that is complete with it.
    fn add(&mut self, samples: &[i16]) -> Option<Vec<i16>> {
        self.heard.extend_from_slice(samples);
        while (self.levels.len() + 1) * FRAME <= self.heard.len() {
            let from = self.levels.len() * FRAME;
            self.levels.push(loudness(&self.heard[from..from + FRAME]));
        }
        let at = match self.levels.len() {
            n if n >= LONGEST => self.quietest(),
            n if n >= SHORTEST && self.pausing() => n - PAUSE / 2,
            _ => return None,
        };
        let rest = self.heard.split_off(at * FRAME);
        self.levels.drain(..at);
        Some(std::mem::replace(&mut self.heard, rest))
    }

    /// What is left at the end. A click on the button is not speech.
    fn rest(self) -> Option<Vec<i16>> {
        (self.heard.len() >= RATE / 4).then_some(self.heard)
    }

    fn pausing(&self) -> bool {
        let mut sorted = self.levels.clone();
        sorted.sort_by(f32::total_cmp);
        let voice = sorted[sorted.len() * 9 / 10];
        self.levels[self.levels.len() - PAUSE..].iter().all(|level| *level < voice * QUIET)
    }

    fn quietest(&self) -> usize {
        let from = self.levels.len() - LAST;
        let loud = |at: &usize| self.levels[*at..at + MOMENT].iter().sum::<f32>();
        (from..=self.levels.len() - MOMENT).min_by(|a, b| loud(a).total_cmp(&loud(b))).unwrap_or(from) + MOMENT / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::testing::fake_llama;
    use crate::process::is_alive;

    /// A voice that is not there: a tone, as loud as someone speaking.
    fn speech(seconds: f32) -> Vec<i16> {
        (0..(seconds * RATE as f32) as usize).map(|i| ((i as f32 * 0.2).sin() * 4000.0) as i16).collect()
    }

    fn silence(seconds: f32) -> Vec<i16> {
        (0..(seconds * RATE as f32) as usize).map(|i| (i % 7) as i16 * 10).collect()
    }

    /// Fed as a microphone does it, a tenth of a second at a time.
    fn cut(sound: &[i16]) -> (Vec<f32>, f32) {
        let mut cutter = Cutter::default();
        let seconds = |samples: usize| samples as f32 / RATE as f32;
        let pieces = sound.chunks(RATE / 10).filter_map(|part| cutter.add(part)).map(|piece| seconds(piece.len())).collect();
        (pieces, seconds(cutter.rest().map_or(0, |rest| rest.len())))
    }

    #[test]
    fn speech_is_cut_in_its_pauses() {
        // A pause after two seconds is too early, the one after eight is right.
        let said = [speech(2.0), silence(0.8), speech(5.0), silence(1.0), speech(3.0)].concat();
        let (pieces, rest) = cut(&said);
        assert_eq!(pieces.len(), 1);
        assert!((7.8..8.8).contains(&pieces[0]), "{pieces:?}");
        assert!((pieces[0] + rest - 11.8).abs() < 0.01, "nothing is lost: {pieces:?} and {rest}");
    }

    #[test]
    fn someone_who_never_pauses_is_cut_where_it_is_quietest() {
        let said = [speech(18.0), silence(0.3), speech(15.0)].concat();
        let (pieces, rest) = cut(&said);
        assert_eq!(pieces.len(), 1);
        assert!((18.0..18.3).contains(&pieces[0]), "{pieces:?}");
        assert!((pieces[0] + rest - 33.3).abs() < 0.01, "nothing is lost: {pieces:?} and {rest}");
    }

    #[test]
    fn a_click_on_the_button_is_not_a_piece() {
        assert_eq!(cut(&speech(0.1)), (vec![], 0.0));
        assert_eq!(cut(&speech(1.0)), (vec![], 1.0));
    }

    #[test]
    fn a_whisper_moves_the_level_and_a_shout_fills_it() {
        assert_eq!(level(&[0; 160]), 0.0);
        let whisper = level(&[200; 160]);
        assert!((0.1..0.5).contains(&whisper), "{whisper}");
        assert_eq!(level(&[20_000; 160]), 1.0);
    }

    #[test]
    fn only_what_was_said_is_left() {
        assert_eq!(words("language English<asr_text>Hello  there.\n"), "Hello there.");
        assert_eq!(words("  Hello. "), "Hello.");
        assert_eq!(words("language None<asr_text>"), "");
    }

    #[test]
    fn a_wav_says_what_is_in_it() {
        let file = wav(&[1, -2, 3]);
        assert_eq!(file.len(), 50);
        assert_eq!((&file[..4], &file[8..16], &file[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()), 42);
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 16_000);
        assert_eq!(file[44..], [1, 0, 254, 255, 3, 0]);
    }

    #[test]
    fn the_speech_model_stays_off_the_graphics() {
        let binary = BinaryInfo { argv_prefix: vec!["serve".into()], ..BinaryInfo::missing() };
        let args = server_args(&binary, &["m.gguf".into(), "p.gguf".into()], 4321).join(" ");
        assert!(args.starts_with("serve --model m.gguf --mmproj p.gguf --host 127.0.0.1 --port 4321 "), "{args}");
        assert!(args.contains("--gpu-layers 0") && args.contains("--no-mmproj-offload"), "{args}");
    }

    struct Setup {
        dir: PathBuf,
        dictation: Arc<Dictation>,
        events: mpsc::Receiver<Event>,
        binary: BinaryInfo,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            self.dictation.shutdown();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// With both files there, unless `empty`, and llama.cpp's stand-in, which writes down how long a piece is.
    fn setup(name: &str, open: Open, keep: Duration, empty: bool) -> Setup {
        let dir = std::env::temp_dir().join(format!("lb-dictation-{name}-{}", crate::conversations::uuid_v4()));
        std::fs::create_dir_all(dir.join(REPO)).unwrap();
        for (file, _) in FILES.iter().filter(|_| !empty) {
            std::fs::write(dir.join(REPO).join(file), "speech").unwrap();
        }
        let (tell, events) = mpsc::channel();
        let tell = Mutex::new(tell);
        let client = HfClient::production(Arc::new(AtomicBool::new(false)));
        let dictation = Arc::new(Dictation::with(dir.clone(), client, open, keep, move |event| {
            let _ = tell.lock().unwrap().send(event);
        }));
        let binary = BinaryInfo { path: fake_llama().to_string_lossy().into_owned(), argv_prefix: vec!["serve".into()], ..BinaryInfo::missing() };
        Setup { dir, dictation, events, binary }
    }

    impl Setup {
        /// What is written until it is over, and how it ended.
        fn until_over(&self) -> (Vec<String>, View) {
            let mut texts = Vec::new();
            loop {
                match self.events.recv_timeout(Duration::from_secs(30)).expect("an end") {
                    Event::Text(text) => texts.push(text),
                    Event::Changed(view) if view.phase == Phase::Idle => return (texts, view),
                    Event::Changed(_) => {}
                }
            }
        }
    }

    /// Seven seconds of talking and a pause, all at once, and then silence.
    struct Quick(Option<Vec<i16>>);

    impl Hears for Quick {
        fn read(&mut self) -> Result<Vec<i16>, String> {
            thread::sleep(Duration::from_millis(20));
            Ok(self.0.take().unwrap_or_else(|| silence(0.1)))
        }
    }

    fn quick() -> Result<Box<dyn Hears>, String> {
        Ok(Box::new(Quick(Some([speech(7.0), silence(0.8)].concat()))))
    }

    #[test]
    fn what_is_said_is_written_down_while_someone_still_talks() {
        let one = setup("said", quick, KEEP, false);
        assert_eq!(one.dictation.start(one.binary.clone()).unwrap().phase, Phase::Listening);
        assert!(one.dictation.start(one.binary.clone()).is_err(), "one at a time");
        assert!(one.dictation.remove().is_err(), "the model is in use");
        let first = loop {
            match one.events.recv_timeout(Duration::from_secs(30)).unwrap() {
                Event::Text(text) => break text,
                Event::Changed(view) => assert_eq!(view.phase, Phase::Listening),
            }
        };
        assert!(first.starts_with("I heard 7."), "{first}");
        thread::sleep(Duration::from_millis(400));
        one.dictation.stop();
        let (rest, view) = one.until_over();
        assert_eq!((rest.len(), view.talk, view.error), (1, 1, None));

        // The model is still loaded, and is used again.
        let pid = || one.dictation.state().server.as_ref().map(|server| server.child.lock().unwrap().id());
        let before = pid().unwrap();
        one.dictation.start(one.binary.clone()).unwrap();
        one.dictation.stop();
        assert!(!one.until_over().0.is_empty());
        assert_eq!(pid(), Some(before));
        assert!(!one.dictation.remove().unwrap().ready);
        assert!(!is_alive(before) && !one.dir.exists());
    }

    #[test]
    fn what_was_cancelled_is_not_written_down() {
        let one = setup("cancelled", quick, Duration::from_millis(200), false);
        one.dictation.start(one.binary.clone()).unwrap();
        one.dictation.cancel();
        let (texts, view) = one.until_over();
        assert_eq!((texts.len(), view.error), (0, None));
    }

    #[test]
    fn the_speech_model_is_let_go_after_a_while() {
        let one = setup("idle", quick, Duration::from_millis(200), false);
        one.dictation.start(one.binary.clone()).unwrap();
        one.dictation.stop();
        one.until_over();
        let until = Instant::now() + Duration::from_secs(10);
        while one.dictation.state().server.is_some() {
            assert!(Instant::now() < until, "it is still loaded");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn it_says_why_it_cannot_listen() {
        let one = setup("refused", || Err("No microphone was found.".into()), KEEP, false);
        assert_eq!(one.dictation.start(one.binary.clone()).unwrap_err(), "No microphone was found.");
        assert_eq!(one.dictation.view().phase, Phase::Idle);
        assert!(one.dictation.start(BinaryInfo::missing()).unwrap_err().contains("needs llama.cpp"));

        struct Unplugged;
        impl Hears for Unplugged {
            fn read(&mut self) -> Result<Vec<i16>, String> {
                Err("The microphone was disconnected.".into())
            }
        }
        let two = setup("unplugged", || Ok(Box::new(Unplugged)), KEEP, false);
        two.dictation.start(two.binary.clone()).unwrap();
        assert_eq!(two.until_over().1.error.as_deref(), Some("The microphone was disconnected."));

        let three = setup("no model", quick, KEEP, true);
        let view = three.dictation.view();
        assert_eq!((view.ready, view.received, view.size), (false, 0, 1_019_142_080));
        assert!(three.dictation.start(three.binary.clone()).unwrap_err().contains("speech model"));
        let offline = Arc::new(NetworkGate::new(true));
        assert_eq!(three.dictation.download(&offline).unwrap_err(), crate::network::OFFLINE_MESSAGE);
    }
}
