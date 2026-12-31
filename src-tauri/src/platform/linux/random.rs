//! Random numbers.

/// Fill `bytes` from the system. False when it has none to give.
pub fn fill(bytes: &mut [u8]) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open("/dev/urandom") else { return false };
    file.read_exact(bytes).is_ok()
}
