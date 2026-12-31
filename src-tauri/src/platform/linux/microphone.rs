//! Listens to the microphone that is chosen in the desktop's sound settings.
//!
//! Every desktop has one of these small recorders, and each writes plain
//! samples to its output. So nothing of a sound system has to be built in, and
//! the app starts the same on a computer without any of them.

use crate::dictation::RATE;
use crate::process::{command, find_program, kill_group, spawn_group, Listing, HELPERS, SIGTERM};
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// PulseAudio's, which PipeWire answers too, ALSA's, and PipeWire's own.
const RECORDERS: [(&str, &[&str]); 3] = [
    ("parec", &["--raw", "--format=s16le", "--rate=16000", "--channels=1", "--latency-msec=50", "--client-name=Lowerbeam"]),
    ("arecord", &["-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"]),
    ("pw-record", &["--raw", "--format=s16", "--rate=16000", "--channels=1", "-"]),
];

/// A microphone always sends something, silence too.
const ANSWERS: Duration = Duration::from_secs(5);

pub struct Microphone {
    child: Child,
    heard: Receiver<Vec<u8>>,
    /// Half a sample, when a piece ended within one.
    odd: Option<u8>,
    first: Vec<i16>,
    said: Option<JoinHandle<String>>,
    _listing: Listing<'static>,
}

impl Drop for Microphone {
    fn drop(&mut self) {
        kill_group(self.child.id(), SIGTERM);
        let _ = self.child.wait();
    }
}

impl Microphone {
    pub fn open() -> Result<Self, String> {
        for (name, args) in RECORDERS {
            match Self::with(find_program(name, None), args) {
                Err(None) => continue,
                Err(Some(why)) => return Err(why),
                Ok(microphone) => return Ok(microphone),
            }
        }
        Err("No program to record with was found. Install pulseaudio-utils, alsa-utils or pipewire.".into())
    }

    /// Err(None) when that program is not installed.
    fn with(program: PathBuf, args: &[&str]) -> Result<Self, Option<String>> {
        let mut cmd = command(program);
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match spawn_group(&mut cmd) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(None),
            other => other.map_err(|e| Some(format!("The microphone could not be used: {e}")))?,
        };
        let listing = HELPERS.list(&child);
        let (tell, heard) = mpsc::channel();
        let (output, errors) = (child.stdout.take(), child.stderr.take());
        thread::spawn(move || {
            let Some(mut output) = output else { return };
            let mut part = [0u8; RATE / 5];
            while let Ok(n @ 1..) = output.read(&mut part) {
                if tell.send(part[..n].to_vec()).is_err() {
                    return;
                }
            }
        });
        let said = thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut errors) = errors {
                let _ = errors.read_to_string(&mut text);
            }
            text
        });
        let mut microphone = Self { child, heard, odd: None, first: Vec::new(), said: Some(said), _listing: listing };
        // One that is refused says so now, and not after the person has spoken.
        microphone.first = microphone.next(ANSWERS).map_err(Some)?;
        Ok(microphone)
    }

    /// What came in since the last time. Waits for about a tenth of a second of it.
    pub fn read(&mut self) -> Result<Vec<i16>, String> {
        let mut heard = std::mem::take(&mut self.first);
        let until = Instant::now() + Duration::from_millis(100);
        if heard.is_empty() {
            heard = self.next(ANSWERS)?;
        }
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.heard.recv_timeout(left) {
                Ok(bytes) => heard.extend(self.samples(&bytes)),
                // An end is found at the next call.
                Err(_) => break,
            }
        }
        Ok(heard)
    }

    fn next(&mut self, wait: Duration) -> Result<Vec<i16>, String> {
        match self.heard.recv_timeout(wait) {
            Ok(bytes) => Ok(self.samples(&bytes)),
            Err(RecvTimeoutError::Timeout) => Err("The microphone does not answer.".into()),
            Err(RecvTimeoutError::Disconnected) => {
                let said = self.said.take().and_then(|said| said.join().ok()).unwrap_or_default();
                let line = said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it was disconnected").trim().to_string();
                Err(format!("The microphone could not be used: {line}"))
            }
        }
    }

    fn samples(&mut self, bytes: &[u8]) -> Vec<i16> {
        let whole: Vec<u8> = self.odd.take().into_iter().chain(bytes.iter().copied()).collect();
        let pairs = whole.chunks_exact(2);
        self.odd = pairs.remainder().first().copied();
        pairs.map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Result<Microphone, Option<String>> {
        Microphone::with(PathBuf::from("/bin/sh"), &["-c", script])
    }

    #[test]
    fn samples_come_through_in_order_whatever_the_pieces() {
        let mut microphone = shell("printf '\\001\\000\\002'; sleep 0.05; printf '\\000\\377\\377'; exec sleep 30").unwrap();
        let mut heard = Vec::new();
        while heard.len() < 3 {
            heard.extend(microphone.read().unwrap());
        }
        assert_eq!(heard, [1, 2, -1]);
        let pid = microphone.child.id();
        drop(microphone);
        assert!(!crate::process::is_alive(pid));
    }

    #[test]
    fn one_that_is_refused_says_why() {
        let refused = shell("echo 'Stream error: No such entity' >&2; exit 1").err().flatten().unwrap();
        assert_eq!(refused, "The microphone could not be used: Stream error: No such entity");
        assert!(matches!(Microphone::with(PathBuf::from("/nowhere/parec"), &[]), Err(None)));
    }
}
