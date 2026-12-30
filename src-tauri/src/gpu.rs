//! GPU sensors and VRAM, matching Electron's `gpuReadout.ts` and `shared/gpuReadout.ts`.
//!
//! AMD readings come from amdgpu sysfs. NVIDIA uses nvidia-smi, then hwmon.
//! ROCm VRAM is read from `rocm-smi` when sysfs has no total. Methods do not throw.

use crate::types::GpuSensor;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const DRM: &str = "/sys/class/drm";

/// One read at a time. The panel polls every couple of seconds, and
/// nvidia-smi is a process: a second call while the first is still running
/// would stack. A caller that arrives mid-read waits for it and shares its
/// result instead of starting another.
struct Flight<T> {
    current: Mutex<Option<Arc<Slot<T>>>>,
}

struct Slot<T> {
    value: Mutex<Option<T>>,
    done: Condvar,
}

/// Wakes the waiters and clears the flight even if the read panics.
struct Landing<'a, T> {
    flight: &'a Flight<T>,
    slot: Arc<Slot<T>>,
}

impl<T> Drop for Landing<'_, T> {
    fn drop(&mut self) {
        *self.flight.current.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // Waiters wake to a missing value if the read failed to produce one.
        let _guard = self.slot.value.lock().unwrap_or_else(|e| e.into_inner());
        self.slot.done.notify_all();
    }
}

impl<T: Clone + Default> Flight<T> {
    const fn new() -> Self {
        Self { current: Mutex::new(None) }
    }

    fn run(&self, read: impl FnOnce() -> T) -> T {
        let joined = {
            let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
            match current.as_ref() {
                Some(slot) => Some(slot.clone()),
                None => {
                    *current = Some(Arc::new(Slot { value: Mutex::new(None), done: Condvar::new() }));
                    None
                }
            }
        };
        if let Some(slot) = joined {
            let mut value = slot.value.lock().unwrap_or_else(|e| e.into_inner());
            // `current` is cleared by the reader's landing, so a read that
            // finished before this lock is seen as a stored value or a cleared flight.
            while value.is_none() && Self::still_flying(self, &slot) {
                value = slot.done.wait(value).unwrap_or_else(|e| e.into_inner());
            }
            return value.clone().unwrap_or_default();
        }
        let slot = self.current.lock().unwrap_or_else(|e| e.into_inner()).clone().expect("flight was just started");
        let landing = Landing { flight: self, slot: slot.clone() };
        let result = read();
        *slot.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(result.clone());
        drop(landing);
        result
    }

    fn still_flying(&self, slot: &Arc<Slot<T>>) -> bool {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|now| Arc::ptr_eq(now, slot))
    }
}

static SENSOR_FLIGHT: Flight<Vec<GpuSensor>> = Flight::new();

pub trait SensorIo {
    fn read(&self, path: &str) -> Option<String>;
    fn list(&self, path: &str) -> Vec<String>;
    fn nvidia_smi(&self) -> Option<String>;
    fn rocm_smi(&self) -> Option<String>;
}

pub struct HostSensorIo;

impl SensorIo for HostSensorIo {
    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(path).ok()
    }
    fn list(&self, path: &str) -> Vec<String> {
        fs::read_dir(path)
            .ok()
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
    fn nvidia_smi(&self) -> Option<String> {
        run_tool(&["nvidia-smi", "/usr/bin/nvidia-smi"], &nvidia_smi_args())
    }
    fn rocm_smi(&self) -> Option<String> {
        run_tool(
            &["rocm-smi", "/usr/bin/rocm-smi"],
            &["--showmeminfo", "vram", "--csv"],
        )
    }
}

/// `pci.device_id` is the maker and the device in one, and stands in for a
/// `pci.vendor_id` too: drivers that do not know that name refuse it all.
fn nvidia_smi_args() -> Vec<String> {
    vec![
        "--query-gpu=temperature.gpu,power.draw,power.limit,clocks.sm,clocks.max.sm,clocks_event_reasons.sw_power_cap,clocks_event_reasons.hw_thermal_slowdown,pci.device_id,pci.device_id,memory.total,name".into(),
        "--format=csv,noheader,nounits".into(),
    ]
}

fn run_tool(bins: &[&str], args: &[impl AsRef<str>]) -> Option<String> {
    let args: Vec<&str> = args.iter().map(|a| a.as_ref()).collect();
    // On Windows `/usr/bin` is a folder anyone on the computer may make.
    for bin in bins.iter().filter(|bin| !cfg!(windows) || !bin.contains('/')) {
        let mut cmd = crate::process::command(bin);
        crate::process::quiet(&mut cmd).args(&args);
        if let Ok(output) = wait_timeout(cmd, Duration::from_millis(2500)) {
            if output.status.success() || !output.stdout.is_empty() {
                return Some(String::from_utf8_lossy(&output.stdout).into_owned());
            }
        }
    }
    None
}

fn wait_timeout(mut cmd: Command, timeout: Duration) -> std::io::Result<std::process::Output> {
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());
    let mut child = cmd.spawn()?;
    let start = std::time::Instant::now();
    loop {
        if let Some(_status) = child.try_wait()? {
            return child.wait_with_output();
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "gpu tool timed out"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn read_host_gpu_sensors() -> Vec<GpuSensor> {
    SENSOR_FLIGHT.run(|| read_gpu_sensors(&HostSensorIo))
}

pub fn read_gpu_sensors(io: &dyn SensorIo) -> Vec<GpuSensor> {
    let mut cards: Vec<String> = io
        .list(DRM)
        .into_iter()
        .filter(|name| name.starts_with("card") && name[4..].chars().all(|c| c.is_ascii_digit()) && name.len() > 4)
        .collect();
    cards.sort_by_key(|name| name[4..].parse::<u32>().unwrap_or(0));

    struct CardRef {
        card: String,
        driver: String,
        vendor_id: Option<String>,
        device_id: Option<String>,
    }
    let mut refs = Vec::new();
    for card in &cards {
        let base = format!("{DRM}/{card}/device");
        let uevent = io.read(&format!("{base}/uevent"));
        refs.push(CardRef {
            card: card.clone(),
            driver: uevent
                .as_deref()
                .and_then(|text| {
                    text.lines()
                        .find_map(|line| line.strip_prefix("DRIVER=").map(|v| v.trim().to_string()))
                })
                .unwrap_or_default(),
            vendor_id: parse_pci_id(io.read(&format!("{base}/vendor")).as_deref()),
            device_id: parse_pci_id(io.read(&format!("{base}/device")).as_deref()),
        });
    }

    let mut sensors = Vec::new();
    let mut nvidia = Vec::new();
    for card in &refs {
        match card_kind(card.driver.as_str(), card.vendor_id.as_deref()) {
            Some("amd") => {
                if let Some(sensor) = read_card(io, &card.card, "amd", card.vendor_id.clone(), card.device_id.clone()) {
                    sensors.push(sensor);
                }
            }
            Some("nvidia") => nvidia.push(card),
            _ => {}
        }
    }

    if !nvidia.is_empty() || cards.is_empty() {
        let from_smi = io.nvidia_smi().map(|text| parse_nvidia_smi(&text)).unwrap_or_default();
        if !from_smi.is_empty() {
            sensors.extend(from_smi);
        } else {
            for card in nvidia {
                if let Some(sensor) = read_card(io, &card.card, "nvidia", card.vendor_id.clone(), card.device_id.clone()) {
                    sensors.push(sensor);
                }
            }
        }
    }

    if sensors.iter().all(|s| s.vram_mi_b.is_none()) {
        if let Some(text) = io.rocm_smi() {
            if let Some(vram) = parse_rocm_vram_mib(&text) {
                if let Some(first) = sensors.first_mut() {
                    first.vram_mi_b = Some(vram);
                } else {
                    sensors.push(GpuSensor {
                        id: "rocm0".into(),
                        vendor: "amd".into(),
                        vendor_id: Some("0x1002".into()),
                        device_id: None,
                        name: None,
                        vram_mi_b: Some(vram),
                        temp_c: None,
                        junction_c: None,
                        power_w: None,
                        power_limit_w: None,
                        clock_mhz: None,
                        clock_max_mhz: None,
                        limit: None,
                    });
                }
            }
        }
    }
    sensors
}

fn card_kind(driver: &str, vendor_id: Option<&str>) -> Option<&'static str> {
    if driver == "amdgpu" || (vendor_id == Some("0x1002") && driver != "nvidia" && driver != "nouveau") {
        return Some("amd");
    }
    if driver == "nvidia" || driver == "nouveau" || vendor_id == Some("0x10de") {
        return Some("nvidia");
    }
    None
}

fn read_card(
    io: &dyn SensorIo,
    card: &str,
    vendor: &str,
    vendor_id: Option<String>,
    device_id: Option<String>,
) -> Option<GpuSensor> {
    let base = format!("{DRM}/{card}/device");
    let hwmon = io
        .list(&format!("{base}/hwmon"))
        .into_iter()
        .find(|name| name.starts_with("hwmon") && name[5..].chars().all(|c| c.is_ascii_digit()));
    let h = hwmon.map(|name| format!("{base}/hwmon/{name}"));
    let temp1 = h.as_ref().and_then(|p| io.read(&format!("{p}/temp1_input")));
    let temp2 = h.as_ref().and_then(|p| io.read(&format!("{p}/temp2_input")));
    let temp1_crit = h.as_ref().and_then(|p| io.read(&format!("{p}/temp1_crit")));
    let temp2_crit = h.as_ref().and_then(|p| io.read(&format!("{p}/temp2_crit")));
    let power = h.as_ref().and_then(|p| io.read(&format!("{p}/power1_average")));
    let cap = h.as_ref().and_then(|p| io.read(&format!("{p}/power1_cap")));
    let freq = h.as_ref().and_then(|p| io.read(&format!("{p}/freq1_input")));
    let sclk = io.read(&format!("{base}/pp_dpm_sclk"));
    let vram = io.read(&format!("{base}/mem_info_vram_total"));
    let dpm = parse_pp_dpm(sclk.as_deref());
    let temp_c = milli_c(temp1.as_deref());
    let junction_c = milli_c(temp2.as_deref());
    let power_w = micro_w(power.as_deref());
    let power_limit_w = micro_w(cap.as_deref());
    let clock_mhz = dpm.0.or_else(|| freq_mhz(freq.as_deref()));
    if temp_c.is_none() && junction_c.is_none() && power_w.is_none() && clock_mhz.is_none() {
        return None;
    }
    Some(GpuSensor {
        id: card.to_string(),
        vendor: vendor.to_string(),
        vendor_id,
        device_id,
        name: None,
        vram_mi_b: vram_bytes_to_mib(vram.as_deref()),
        temp_c,
        junction_c,
        power_w,
        power_limit_w,
        clock_mhz,
        clock_max_mhz: dpm.1,
        limit: decide_limit(
            temp_c,
            junction_c,
            milli_c(temp1_crit.as_deref()),
            milli_c(temp2_crit.as_deref()),
            power_w,
            power_limit_w,
            false,
            false,
        ),
    })
}

pub fn parse_pci_id(text: Option<&str>) -> Option<String> {
    let text = text?.trim();
    let hex = if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        rest
    } else if text.len() == 4 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        text
    } else {
        return None;
    };
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(format!("0x{n:04x}"))
}

pub fn parse_pp_dpm(text: Option<&str>) -> (Option<f64>, Option<f64>) {
    let Some(text) = text else { return (None, None) };
    let mut current = None;
    let mut max: Option<f64> = None;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let Some(idx) = lower.find("mhz") else { continue };
        let before = line[..idx].trim();
        let num = before
            .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .and_then(|s| s.parse::<f64>().ok());
        let Some(mhz) = num.filter(|n| n.is_finite() && *n <= 10_000.0) else { continue };
        max = Some(max.map(|m| m.max(mhz)).unwrap_or(mhz));
        if line.contains('*') {
            current = Some(mhz);
        }
    }
    (current, max)
}

pub fn parse_nvidia_smi(text: &str) -> Vec<GpuSensor> {
    let mut sensors = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let cols = parse_csv_line(line);
        if cols.len() < 11 {
            continue;
        }
        if cols[0] == "temperature.gpu" {
            continue;
        }
        let name = cols[10..].join(", ").trim().to_string();
        let temp_c = optional_number(&cols[0]);
        let power_w = optional_number(&cols[1]);
        let power_limit_w = optional_number(&cols[2]);
        let clock_mhz = optional_number(&cols[3]);
        let clock_max_mhz = optional_number(&cols[4]);
        let (vendor_id, device_id) = nvidia_ids(&cols[7], &cols[8]);
        if temp_c.is_none() && power_w.is_none() && clock_mhz.is_none() {
            continue;
        }
        sensors.push(GpuSensor {
            id: format!("nvidia{}", sensors.len()),
            vendor: "nvidia".into(),
            vendor_id,
            device_id,
            name: if name.is_empty() { None } else { Some(name) },
            vram_mi_b: optional_number(&cols[9]),
            temp_c,
            junction_c: None,
            power_w,
            power_limit_w,
            clock_mhz,
            clock_max_mhz,
            limit: decide_limit(
                temp_c,
                None,
                None,
                None,
                power_w,
                power_limit_w,
                is_active(&cols[6]),
                is_active(&cols[5]),
            ),
        });
    }
    sensors
}

/// `0x1D0110DE` is device 1d01 from maker 10de.
fn nvidia_ids(vendor: &str, device: &str) -> (Option<String>, Option<String>) {
    let both = device.trim().trim_start_matches("0x").trim_start_matches("0X");
    match u32::from_str_radix(both, 16) {
        Ok(id) if id > 0xffff => (Some(format!("0x{:04x}", id & 0xffff)), Some(format!("0x{:04x}", id >> 16))),
        _ => (parse_pci_id(Some(vendor)), parse_pci_id(Some(device))),
    }
}

pub fn parse_rocm_vram_mib(text: &str) -> Option<f64> {
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if !(lower.contains("vram") || lower.contains("total")) {
            continue;
        }
        for part in line.split(|c: char| !c.is_ascii_digit()) {
            if let Ok(n) = part.parse::<u64>() {
                if n > 256 {
                    // rocm-smi often prints bytes.
                    return Some(if n > 1_000_000 { (n / (1024 * 1024)) as f64 } else { n as f64 });
                }
            }
        }
    }
    None
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                cols.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    cols.push(cur.trim().to_string());
    cols
}

fn optional_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("n/a") || trimmed == "[N/A]" {
        return None;
    }
    trimmed.parse().ok().filter(|n: &f64| n.is_finite())
}

fn is_active(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("active")
}

fn decide_limit(
    temp_c: Option<f64>,
    junction_c: Option<f64>,
    temp_limit_c: Option<f64>,
    junction_limit_c: Option<f64>,
    power_w: Option<f64>,
    power_limit_w: Option<f64>,
    thermal_flag: bool,
    power_flag: bool,
) -> Option<String> {
    let junction_hot = junction_c.is_some() && junction_limit_c.is_some() && junction_c.unwrap() >= junction_limit_c.unwrap() - 2.0;
    let edge_hot = junction_c.is_none()
        && temp_c.is_some()
        && temp_limit_c.is_some()
        && temp_c.unwrap() >= temp_limit_c.unwrap() - 2.0;
    let hot = thermal_flag || junction_hot || edge_hot;
    let powered = power_flag
        || (power_w.is_some()
            && power_limit_w.is_some()
            && power_limit_w.unwrap() > 0.0
            && power_w.unwrap() >= power_limit_w.unwrap() * 0.97);
    match (hot, powered) {
        (true, true) => Some("temperature-and-power".into()),
        (true, false) => Some("temperature".into()),
        (false, true) => Some("power".into()),
        _ => None,
    }
}

fn first_number(text: Option<&str>) -> Option<f64> {
    let text = text?.trim();
    let mut start = None;
    for (i, ch) in text.char_indices() {
        if ch.is_ascii_digit() || ch == '-' || ch == '.' {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    let rest = &text[start..];
    let end = rest
        .char_indices()
        .find(|(_, ch)| !ch.is_ascii_digit() && *ch != '.' && *ch != '-')
        .map(|(i, _)| i)
        .unwrap_or(rest.len());
    rest[..end].parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

fn milli_c(text: Option<&str>) -> Option<f64> {
    let c = first_number(text)? / 1000.0;
    (c <= 200.0).then_some(c)
}

fn micro_w(text: Option<&str>) -> Option<f64> {
    let w = first_number(text)? / 1e6;
    (w <= 2000.0).then_some(w)
}

fn freq_mhz(text: Option<&str>) -> Option<f64> {
    let n = first_number(text)?;
    let mhz = if n >= 1_000_000.0 { n / 1e6 } else { n };
    (mhz <= 10_000.0).then_some(mhz)
}

fn vram_bytes_to_mib(text: Option<&str>) -> Option<f64> {
    first_number(text).map(|n| (n / (1024.0 * 1024.0)).round())
}

#[allow(dead_code)]
fn _path(p: &Path) -> &Path {
    p
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// The old guard set a flag and ignored it, so overlapping polls each
    /// ran their own nvidia-smi.
    #[test]
    fn a_read_that_overlaps_another_shares_its_result() {
        static FLIGHT: Flight<Vec<u32>> = Flight::new();
        static READS: AtomicUsize = AtomicUsize::new(0);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let leader = std::thread::spawn(move || {
            FLIGHT.run(|| {
                READS.fetch_add(1, Ordering::SeqCst);
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                vec![7]
            })
        });
        started_rx.recv().unwrap();
        let waiters: Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(|| {
                    FLIGHT.run(|| {
                        READS.fetch_add(1, Ordering::SeqCst);
                        vec![99]
                    })
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(150));
        release_tx.send(()).unwrap();
        assert_eq!(leader.join().unwrap(), vec![7]);
        for waiter in waiters {
            assert_eq!(waiter.join().unwrap(), vec![7]);
        }
        assert_eq!(READS.load(Ordering::SeqCst), 1);
        // Once it has landed, the next read is a fresh one.
        assert_eq!(FLIGHT.run(|| vec![8]), vec![8]);
    }

    #[test]
    fn a_read_that_panics_does_not_leave_the_next_one_waiting() {
        static FLIGHT: Flight<Vec<u32>> = Flight::new();
        let crashed = std::thread::spawn(|| FLIGHT.run(|| panic!("sensor blew up"))).join();
        assert!(crashed.is_err());
        assert_eq!(FLIGHT.run(|| vec![1]), vec![1]);
    }

    use super::*;
    use std::collections::HashMap;

    struct MapIo {
        files: HashMap<String, String>,
        dirs: HashMap<String, Vec<String>>,
        smi: Option<String>,
    }
    impl SensorIo for MapIo {
        fn read(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn list(&self, path: &str) -> Vec<String> {
            self.dirs.get(path).cloned().unwrap_or_default()
        }
        fn nvidia_smi(&self) -> Option<String> {
            self.smi.clone()
        }
        fn rocm_smi(&self) -> Option<String> {
            None
        }
    }

    #[test]
    fn parses_pci_pp_dpm_and_nvidia_smi() {
        assert_eq!(parse_pci_id(Some("0x1002\n")).as_deref(), Some("0x1002"));
        assert_eq!(parse_pci_id(Some("73ff")).as_deref(), Some("0x73ff"));
        let dpm = parse_pp_dpm(Some("0: 500Mhz\n1: 1200Mhz *\n2: 1800Mhz\n"));
        assert_eq!(dpm.0, Some(1200.0));
        assert_eq!(dpm.1, Some(1800.0));
        let row = "45, 30.00, 170.00, 210, 1830, Not Active, Not Active, 0x10de, 0x2484, 8192, NVIDIA GeForce RTX 3070";
        let sensors = parse_nvidia_smi(row);
        assert_eq!(sensors.len(), 1);
        assert_eq!(sensors[0].vram_mi_b, Some(8192.0));
        assert_eq!(sensors[0].name.as_deref(), Some("NVIDIA GeForce RTX 3070"));
        assert_eq!((sensors[0].vendor_id.as_deref(), sensors[0].device_id.as_deref()), (Some("0x10de"), Some("0x2484")));
        // As driver 560 answers, for a card with no power reading.
        let row = "29, [N/A], 30.00, 607, 1911, Not Active, Not Active, 0x1D0110DE, 0x1D0110DE, 2048, NVIDIA GeForce GT 1030";
        let sensors = parse_nvidia_smi(row);
        assert_eq!((sensors[0].vendor_id.as_deref(), sensors[0].device_id.as_deref()), (Some("0x10de"), Some("0x1d01")));
        assert_eq!((sensors[0].temp_c, sensors[0].power_w), (Some(29.0), None));
    }

    #[test]
    fn reads_amd_sysfs_card() {
        let mut files = HashMap::new();
        files.insert("/sys/class/drm/card0/device/vendor".into(), "0x1002\n".into());
        files.insert("/sys/class/drm/card0/device/device".into(), "0x73ff\n".into());
        files.insert("/sys/class/drm/card0/device/uevent".into(), "DRIVER=amdgpu\n".into());
        files.insert("/sys/class/drm/card0/device/hwmon/hwmon0/temp1_input".into(), "45000\n".into());
        files.insert("/sys/class/drm/card0/device/mem_info_vram_total".into(), "8573157376\n".into());
        let mut dirs = HashMap::new();
        dirs.insert("/sys/class/drm".into(), vec!["card0".into(), "card0-DP-1".into()]);
        dirs.insert("/sys/class/drm/card0/device/hwmon".into(), vec!["hwmon0".into()]);
        let io = MapIo { files, dirs, smi: None };
        let sensors = read_gpu_sensors(&io);
        assert_eq!(sensors.len(), 1);
        assert_eq!(sensors[0].vendor, "amd");
        assert_eq!(sensors[0].temp_c, Some(45.0));
        assert_eq!(sensors[0].vram_mi_b, Some(8176.0));
    }
}
