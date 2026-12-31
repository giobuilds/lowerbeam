//! Listens to the microphone that is chosen in Windows' sound settings.

use crate::dictation::RATE;
use std::time::{Duration, Instant};
use windows::core::Error;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};

/// How much Windows keeps for us, in units of 100 ns: a second.
const KEPT: i64 = 10_000_000;

/// Windows' sound works on the thread that opened it, for as long as this lives.
struct Com;

impl Com {
    fn start() -> Result<Self, Error> {
        // SAFETY: ended by the drop, on the same thread, as `Microphone` cannot be sent to another.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map(|()| Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start` was called on this thread and worked.
        unsafe { CoUninitialize() };
    }
}

pub struct Microphone {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    /// Last, as it has to outlive the other two.
    _com: Com,
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // SAFETY: the client is alive. What it says no longer matters.
        let _ = unsafe { self.client.Stop() };
    }
}

fn why(error: &Error) -> String {
    match error.code() {
        E_ACCESSDENIED => "Windows does not let Lowerbeam use the microphone. Allow it in Windows under Settings > Privacy & security > Microphone.".into(),
        AUDCLNT_E_DEVICE_INVALIDATED => "The microphone was disconnected.".into(),
        code if code == ERROR_NOT_FOUND.to_hresult() => "No microphone was found.".into(),
        _ => format!("The microphone could not be used: {}", error.message().trim()),
    }
}

impl Microphone {
    pub fn open() -> Result<Self, String> {
        Self::opened().map_err(|error| why(&error))
    }

    fn opened() -> Result<Self, Error> {
        let com = Com::start()?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: `com` was started on this thread, and `format` lives through the call that reads it.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(eCapture, eConsole)?.Activate(CLSCTX_ALL, None)?;
            // Windows turns whatever the microphone gives into this format.
            let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, convert, KEPT, 0, &format, None)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self { capture, client, _com: com })
        }
    }

    /// What came in since the last time. Waits for about a tenth of a second of it.
    pub fn read(&mut self) -> Result<Vec<i16>, String> {
        let mut heard = Vec::new();
        let until = Instant::now() + Duration::from_millis(100);
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
            while self.packet(&mut heard).map_err(|error| why(&error))? {}
        }
        Ok(heard)
    }

    /// Takes one packet, if there is one.
    fn packet(&self, heard: &mut Vec<i16>) -> Result<bool, Error> {
        let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
        // SAFETY: Windows points `data` at `frames` samples of the format that was asked
        // for, which stay there until they are released.
        unsafe {
            if self.capture.GetNextPacketSize()? == 0 {
                return Ok(false);
            }
            self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            if silent || data.is_null() {
                heard.resize(heard.len() + frames as usize, 0);
            } else {
                heard.extend_from_slice(std::slice::from_raw_parts(data.cast::<i16>(), frames as usize));
            }
            self.capture.ReleaseBuffer(frames)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_that_cannot_be_used_says_why() {
        assert!(why(&Error::from(E_ACCESSDENIED)).contains("Privacy & security"));
        assert_eq!(why(&Error::from(ERROR_NOT_FOUND.to_hresult())), "No microphone was found.");
        assert_eq!(why(&Error::from(AUDCLNT_E_DEVICE_INVALIDATED)), "The microphone was disconnected.");
    }
}
