//! File names: when two are one file, and which are kept from a coding run.

use std::fs;
use std::path::{Path, PathBuf};

/// Where Windows and programs on it keep passwords and keys, in `AppData`.
const KEYRINGS: &[&str] = &[
    "Roaming/Microsoft/Credentials", "Roaming/Microsoft/Protect", "Roaming/Microsoft/Vault", "Roaming/Microsoft/Crypto",
    "Local/Microsoft/Credentials", "Local/Microsoft/Vault", "Roaming/gcloud", "Roaming/GitHub CLI", "Roaming/gnupg",
];

/// Whether two names are one file in the same folder.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Whether Windows could take `name` for some other file or for a device:
/// `a:b` is a hidden part of `a`, dots and spaces at the end are dropped, and
/// `NUL.txt` is not a file.
pub fn odd_name(name: &str) -> bool {
    if name == "." || name == ".." {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|port| {
        stem.strip_prefix(port).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)))
    });
    name.contains(|c: char| c.is_control() || ":<>\"|?*".contains(c))
        || name.ends_with(['.', ' '])
        || numbered
        || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
}

/// Why a name is kept out, as `spelled` has it for the lower-case name.
pub fn secret_name(name: &str, parent: Option<&str>, spelled: impl Fn(&str, Option<&str>) -> Option<String>) -> Option<String> {
    // Shown as it is spelled, compared as Windows compares it.
    let lower = name.to_lowercase();
    let named = spelled(&lower, parent.map(str::to_lowercase).as_deref()).map(|why| match why.strip_prefix(&lower) {
        Some(rest) => format!("{name}{rest}"),
        None => why,
    });
    // Git for Windows and curl read `_netrc`, and PuTTY keeps keys in `.ppk`.
    named.or_else(|| (lower == "_netrc" || lower.ends_with(".ppk")).then(|| format!("{name} holds credentials")))
}

/// Whether `abs` is where Windows and programs on it keep passwords and keys.
pub fn in_keyrings(abs: &Path) -> bool {
    if !abs.components().any(|part| part.as_os_str().eq_ignore_ascii_case("AppData")) {
        return false;
    }
    let Some(home) = super::folders::home_dir() else { return false };
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let abs = lower(abs);
    // Paths arrive resolved, and the home folder can itself be a link.
    [fs::canonicalize(&home).unwrap_or_default(), home].iter().any(|home| KEYRINGS.iter().any(|dir| abs.starts_with(lower(&home.join("AppData").join(dir)))))
}

/// The real name of what is at `path`, when that is not `name`. Windows gives
/// long names a short one too, so a run that makes `GIT~1/config` in its copy
/// would have it land in the project's `.git`.
pub fn goes_by(path: &Path, name: &str) -> Option<String> {
    let real = fs::canonicalize(path).ok()?.file_name()?.to_string_lossy().into_owned();
    (!same_name(&real, name)).then_some(real)
}
