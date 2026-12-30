//! System memory, from `/proc/meminfo`. A missing reading is 0 rather than an
//! error, so the Server panel still paints.

use std::fs;

/// Total physical RAM in bytes.
pub fn total_ram_bytes() -> u64 {
    if let Some(kib) = meminfo_kib("MemTotal") {
        return kib.saturating_mul(1024);
    }
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if pages > 0 && size > 0 {
        return (pages as u64).saturating_mul(size as u64);
    }
    0
}

/// Memory a new program can have without pushing others out, in MiB. None where
/// the system does not say.
pub fn available_ram_mib() -> Option<f64> {
    meminfo_kib("MemAvailable").map(|kib| kib as f64 / 1024.0)
}

fn meminfo_kib(key: &str) -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    parse_meminfo_kib(&text, key)
}

fn parse_meminfo_kib(text: &str, key: &str) -> Option<u64> {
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
