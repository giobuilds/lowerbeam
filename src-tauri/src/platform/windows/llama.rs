//! The official llama.cpp build for this system, and what it needs.

use std::path::{Path, PathBuf};

/// The files of a release, after `llama-<tag>-bin-`.
pub const VULKAN_BUILD: &str = "win-vulkan-x64.zip";
pub const CPU_BUILD: &str = "win-cpu-x64.zip";

/// The build beside the program, which `scripts/llama-windows.mjs` puts in the installer.
pub fn included(program: &Path) -> Option<PathBuf> {
    let llama = program.parent()?.join(r"llama.cpp\llama.exe");
    llama.is_file().then_some(llama)
}

/// Why a build did not start, from what it printed. Windows shows nothing for
/// a missing library, only a number as the program ends.
pub fn why_not_started(printed: &str) -> Option<String> {
    printed.trim().is_empty().then(|| "llama.cpp could not start. It needs the Microsoft Visual C++ Redistributable (x64): install it from Microsoft and try again. If it is installed, check that your antivirus has not blocked llama.exe.".into())
}

pub fn no_vulkan_message() -> String {
    "No Vulkan GPU was found. Without a graphics card, as in most virtual machines, choose the CPU build. With one, install the newest driver from its maker (NVIDIA, AMD or Intel) and try again.".into()
}

/// Refuses a system the official build does not run on. There is none that the app itself runs on.
pub fn check_system() -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_the_installer_put_beside_the_program_is_found() {
        let dir = std::env::temp_dir().join(format!("lowerbeam-included-{}", std::process::id()));
        let program = dir.join("lowerbeam.exe");
        let llama = dir.join(r"llama.cpp\llama.exe");
        assert_eq!(included(&program), None);
        std::fs::create_dir_all(llama.parent().unwrap()).unwrap();
        std::fs::write(&llama, "").unwrap();
        assert_eq!(included(&program), Some(llama));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
