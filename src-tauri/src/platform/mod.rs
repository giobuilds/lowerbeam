//! What the app asks of the system it runs on.
//!
//! `linux/` and `windows/` have the same modules, with the same functions in
//! them, and only one of the two is compiled. Everything outside this folder is
//! shared: it calls these and does not ask which system it is on. So a change to
//! one system cannot reach the other, and one that both need is made in both.
//!
//! Tests may still ask. What they check often differs.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use self::linux::*;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    fn files(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files(&path, found);
            } else if path.extension().is_some_and(|end| end == "rs") {
                found.push(path);
            }
        }
    }

    /// A file without its tests, which come last.
    fn code(text: &str) -> &str {
        let tests = ["\n#[cfg(test)]\nmod tests {", "\n#[cfg(all(test, unix))]\nmod tests {", "\n#[cfg(all(test, windows))]\nmod "];
        &text[..tests.iter().filter_map(|start| text.find(start)).min().unwrap_or(text.len())]
    }

    #[test]
    fn only_this_folder_asks_which_system_it_is() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all = Vec::new();
        files(&src, &mut all);
        assert!(all.len() > 80, "{} files", all.len());
        let mut found = Vec::new();
        for file in all {
            let name = file.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            if name.starts_with("platform/") || name.ends_with("_tests.rs") || name == "lifecycle_it.rs" {
                continue;
            }
            let text = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
            for (at, line) in code(&text).lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//")) {
                let asks = ["cfg(", "cfg!(", "cfg_attr("].iter().any(|ask| line.contains(ask)) && ["unix", "windows", "target_os", "target_family"].iter().any(|system| line.contains(system));
                // The one that keeps a console window from opening with the app has to be in main.rs.
                let allowed = line.contains("all(test,") || (name == "main.rs" && line.contains("windows_subsystem"));
                let uses = ["std::os::unix", "std::os::windows", "windows::Win32", "consts::OS"].iter().any(|own| line.contains(own));
                if (asks || uses) && !allowed {
                    found.push(format!("{name}:{}: {}", at + 1, line.trim()));
                }
            }
        }
        assert!(found.is_empty(), "Put this in platform/linux and platform/windows:\n{}", found.join("\n"));
    }

    /// One started any other way gets the AppImage's own library paths.
    #[test]
    fn programs_outside_the_app_are_started_through_process_command() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all = Vec::new();
        files(&src, &mut all);
        for file in all.iter().filter(|file| **file != src.join("process.rs")) {
            let text = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
            assert!(!code(&text).contains("Command::new("), "{} starts a program itself: use process::command", file.display());
        }
    }

    #[test]
    fn both_systems_have_the_same_modules() {
        let modules = |mod_rs: &str| mod_rs.lines().filter(|line| line.starts_with("pub mod ")).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(modules(include_str!("linux/mod.rs")), modules(include_str!("windows/mod.rs")));
    }
}
