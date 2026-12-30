//! Random numbers.

/// Fill `bytes` from the system. False when it has none to give.
pub fn fill(bytes: &mut [u8]) -> bool {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    // SAFETY: the buffer is ours, and its length goes with it.
    unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok()
}
