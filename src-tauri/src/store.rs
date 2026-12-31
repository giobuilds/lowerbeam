//! The Microsoft Store version: the same program, in a package that has
//! llama.cpp in it (`scripts/msix.mjs` makes it). The Store updates both, so
//! this version downloads no llama.cpp and does not look for new releases.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder of the package this program runs from, or None for every other
/// version. A package always has its manifest beside the program.
pub fn package() -> Option<&'static Path> {
    static PACKAGE: OnceLock<Option<PathBuf>> = OnceLock::new();
    PACKAGE.get_or_init(|| package_of(&std::env::current_exe().ok()?)).as_deref()
}

fn package_of(program: &Path) -> Option<PathBuf> {
    let dir = program.parent()?;
    dir.join("AppxManifest.xml").is_file().then(|| dir.to_path_buf())
}

/// The llama.cpp that came with this version, if one did: in the Store's
/// package, in the Windows installer, or in the Linux packages. Its folder can
/// be another one after every update, and an AppImage's is at every start, so
/// this path is never saved.
pub fn llama() -> Option<String> {
    static INCLUDED: OnceLock<Option<String>> = OnceLock::new();
    INCLUDED
        .get_or_init(|| match package() {
            Some(package) => Some(llama_in(package)),
            None => crate::platform::llama::included(&std::env::current_exe().ok()?).map(|path| path.to_string_lossy().into_owned()),
        })
        .clone()
}

fn llama_in(package: &Path) -> String {
    package.join("llama.cpp").join(crate::probe::exe("llama")).to_string_lossy().into_owned()
}

/// Refuses to download a llama.cpp where one is included.
pub fn assert_may_download_llama() -> Result<(), String> {
    match package() {
        Some(_) => Err("This version of Lowerbeam comes with llama.cpp. The Microsoft Store updates both.".into()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_a_program_with_a_manifest_beside_it() {
        let dir = std::env::temp_dir().join(format!("lowerbeam-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(crate::probe::exe("lowerbeam"));
        assert_eq!(package_of(&program), None);
        std::fs::write(dir.join("AppxManifest.xml"), "<Package/>").unwrap();
        assert_eq!(package_of(&program), Some(dir.clone()));
        assert!(Path::new(&llama_in(&dir)).starts_with(dir.join("llama.cpp")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_outside_a_package_may_download_llama() {
        assert_eq!(package(), None);
        assert_eq!(llama(), None);
        assert!(assert_may_download_llama().is_ok());
    }
}
