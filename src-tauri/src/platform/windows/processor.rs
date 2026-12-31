//! What the processor is called, from the registry, where Windows writes it at
//! every start.

/// None where it is not said.
pub fn name() -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut text = [0u16; 256];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: `bytes` is the size of `text`, and Windows ends what it writes with a zero.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .ok()?;
    let end = text.iter().position(|unit| *unit == 0).unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..end])).filter(|name| !name.trim().is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_computer_says_what_its_processor_is() {
        assert!(super::name().is_some());
    }
}
