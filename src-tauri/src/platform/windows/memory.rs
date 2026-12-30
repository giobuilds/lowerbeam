//! System memory, from `GlobalMemoryStatusEx`. A missing reading is 0 rather
//! than an error, so the Server panel still paints.

/// Total physical RAM in bytes.
pub fn total_ram_bytes() -> u64 {
    reading().map_or(0, |memory| memory.ullTotalPhys)
}

/// Memory a new program can have without pushing others out, in MiB. None where
/// the system does not say.
pub fn available_ram_mib() -> Option<f64> {
    reading().map(|memory| memory.ullAvailPhys as f64 / (1024.0 * 1024.0))
}

fn reading() -> Option<windows::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the structure says how long it is, as the call wants.
    unsafe { GlobalMemoryStatusEx(&mut memory) }.ok()?;
    Some(memory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_reports_nonzero_ram() {
        assert!(total_ram_bytes() > 0);
    }
}
