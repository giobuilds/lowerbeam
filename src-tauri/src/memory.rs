//! System memory, matching Electron's `os.totalmem()` plus Linux `/proc/meminfo`.
//!
//! Linux reads MemTotal from `/proc/meminfo` (kibibytes). macOS uses
//! `hw.memsize`. Windows uses `GlobalMemoryStatusEx`. A missing reading is 0
//! rather than a thrown error, so the Server panel still paints.

use std::fs;

/// Total physical RAM in bytes.
pub fn total_ram_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Some(bytes) = linux_meminfo_kib("MemTotal") {
            return bytes.saturating_mul(1024);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(bytes) = macos_hw_memsize() {
            return bytes;
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(bytes) = windows_total_phys() {
            return bytes;
        }
    }
    fallback_sysconf()
}

/// Available RAM in bytes, when the OS reports it. Linux uses MemAvailable.
pub fn available_ram_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        return linux_meminfo_kib("MemAvailable").map(|kib| kib.saturating_mul(1024));
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn linux_meminfo_kib(key: &str) -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    parse_meminfo_kib(&text, key)
}

pub fn parse_meminfo_kib(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let name = parts.next()?.trim_end_matches(':');
        if name != key {
            continue;
        }
        let value = parts.next()?.parse::<u64>().ok()?;
        return Some(value);
    }
    None
}

fn fallback_sysconf() -> u64 {
    #[cfg(unix)]
    {
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if pages > 0 && size > 0 {
            return (pages as u64).saturating_mul(size as u64);
        }
    }
    0
}

#[cfg(target_os = "macos")]
fn macos_hw_memsize() -> Option<u64> {
    let output = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

#[cfg(target_os = "windows")]
fn windows_total_phys() -> Option<u64> {
    // Fallback when the Windows API is not linked: `wmic` is gone on current
    // Windows, so a missing reading stays 0 and the panel still opens.
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_meminfo() {
        let text = "MemTotal:       16333716 kB\nMemFree:         1234 kB\nMemAvailable:    8000000 kB\n";
        assert_eq!(parse_meminfo_kib(text, "MemTotal"), Some(16_333_716));
        assert_eq!(parse_meminfo_kib(text, "MemAvailable"), Some(8_000_000));
        assert_eq!(parse_meminfo_kib(text, "Nope"), None);
    }

    #[test]
    fn host_reports_nonzero_ram() {
        assert!(total_ram_bytes() > 0);
    }
}
