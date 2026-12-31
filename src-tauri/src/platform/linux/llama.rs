//! The official llama.cpp build for this system, and what it needs.

use std::fs;
use std::path::{Path, PathBuf};

use super::distro::Distro;

/// The files of a release, after `llama-<tag>-bin-`.
pub const VULKAN_BUILD: &str = "ubuntu-vulkan-x64.tar.gz";
pub const CPU_BUILD: &str = "ubuntu-x64.tar.gz";

/// The build in the packages, which `scripts/llama-linux.mjs` makes. The .deb,
/// the .rpm and the AppImage all have it in the same place from the program.
pub fn included(program: &Path) -> Option<PathBuf> {
    let llama = program.parent()?.parent()?.join("lib/Lowerbeam/llama.cpp/llama");
    llama.is_file().then_some(llama)
}

/// Why a build did not start, from what it printed.
pub fn why_not_started(printed: &str) -> Option<String> {
    let line = printed.lines().find(|line| line.contains("error while loading shared libraries"))?;
    Some(missing_library(line, &Distro::parse(&fs::read_to_string("/etc/os-release").unwrap_or_default())))
}

/// What to do about a library the system does not have. The official builds
/// need OpenSSL 3, and Arch and Fedora 45 come with OpenSSL 4 alone.
fn missing_library(line: &str, distro: &Distro) -> String {
    let library = line.split("shared libraries: ").nth(1).and_then(|rest| rest.split(':').next()).unwrap_or("").trim();
    let openssl = matches!(library, "libssl.so.3" | "libcrypto.so.3");
    let what = if openssl { format!("OpenSSL 3 ({library})") } else { format!("the library {library}") };
    match distro.install_openssl_3().filter(|_| openssl) {
        None => format!("llama.cpp needs {what}, which is not on this system. Install it and try again, or use your own build."),
        Some(install) => format!("llama.cpp needs {what}, which is not on this system. Run this in a terminal, then try again: {install}"),
    }
}

pub fn no_vulkan_message() -> String {
    format!("No Vulkan GPU was found. Without a graphics card, as in most virtual machines, choose the CPU build. With one, install its Vulkan driver and try again ({}. NVIDIA: the proprietary driver.)", super::distro::VULKAN_PACKAGES)
}

/// Refuses a system the official build does not run on.
pub fn check_system() -> Result<(), String> {
    if let Some(version) = glibc_runtime() {
        if glibc_older_than(&version, "2.34") {
            return Err(format!(
                "The official build needs glibc 2.34 or newer (this system has {version}). Use your own build."
            ));
        }
    }
    Ok(())
}

fn glibc_runtime() -> Option<String> {
    let output = crate::process::command("ldd").arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let text = if text.trim().is_empty() {
        String::from_utf8_lossy(&output.stderr).into_owned()
    } else {
        text.into_owned()
    };
    text.lines().next().and_then(|line| {
        line.split_whitespace()
            .rev()
            .find(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit()))
            .map(str::to_string)
    })
}

fn glibc_older_than(runtime: &str, minimum: &str) -> bool {
    let parse = |text: &str| {
        let mut parts = text.split('.');
        Some((parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?))
    };
    match (parse(runtime), parse(minimum)) {
        (Some(got), Some(need)) => got < need,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_in_a_package_is_found_from_the_program() {
        let root = std::env::temp_dir().join(format!("lowerbeam-included-{}", std::process::id()));
        let program = root.join("usr/bin/lowerbeam");
        let llama = root.join("usr/lib/Lowerbeam/llama.cpp/llama");
        assert_eq!(included(&program), None);
        fs::create_dir_all(llama.parent().unwrap()).unwrap();
        fs::write(&llama, "").unwrap();
        assert_eq!(included(&program), Some(llama));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_missing_library_is_named_with_how_to_install_it() {
        let line = "/x/llama: error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory";
        let arch = missing_library(line, &Distro::parse("ID=arch\n"));
        assert!(arch.contains("needs OpenSSL 3 (libssl.so.3)") && arch.ends_with("try again: sudo pacman -S openssl-3"), "{arch}");
        assert!(missing_library(line, &Distro::parse("")).contains("needs OpenSSL 3 (libssl.so.3)"));
        let other = missing_library("llama: error while loading shared libraries: libgomp.so.1: cannot open", &Distro::parse("ID=arch\n"));
        assert!(other.contains("the library libgomp.so.1") && !other.contains("pacman"), "{other}");
    }

    #[test]
    fn an_older_glibc_is_told_from_a_newer_one() {
        assert!(glibc_older_than("2.31", "2.34") && !glibc_older_than("2.34", "2.34") && !glibc_older_than("2.41", "2.34"));
        assert!(!glibc_older_than("unknown", "2.34"));
    }
}
