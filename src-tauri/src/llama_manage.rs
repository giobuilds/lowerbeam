//! Managed official builds, matching Electron's `llamaManage.ts`.

use crate::types::ManagedBuild;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub fn binary_to_probe(settings: &Value, env_path: Option<&str>) -> Option<String> {
    let chosen = settings
        .get("binaryPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| env_path.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
        .or_else(|| {
            settings
                .pointer("/managedBuild/path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });
    chosen
}

/// The settings as this version of the app reads them.
pub fn for_this_version(settings: Value) -> Value {
    if crate::store::package().is_some() { without_managed(settings) } else { settings }
}

/// The settings without the official build another version downloaded. Both
/// versions use one data folder, and in the Microsoft Store's nothing would
/// update that build, while the newer one in the package stayed unused.
fn without_managed(mut settings: Value) -> Value {
    if let Some(managed) = managed_from_settings(&settings) {
        if settings["binaryPath"] == managed.path.as_str() {
            settings["binaryPath"] = Value::Null;
        }
        settings["managedBuild"] = Value::Null;
    }
    settings
}

/// Every llama.cpp binary that can be found, and the one the app would use:
/// the one named in settings if it is among them, otherwise the first.
pub fn choose_binary(settings: &Value) -> (Vec<crate::types::BinaryInfo>, crate::types::BinaryInfo) {
    let settings = &for_this_version(settings.clone());
    let env_path = std::env::var("LLAMA_SERVER_PATH").ok();
    let discovered = crate::probe::probe_all(binary_to_probe(settings, env_path.as_deref()).as_deref());
    let chosen = settings
        .get("binaryPath")
        .and_then(Value::as_str)
        .and_then(|path| discovered.iter().find(|b| b.path == path).cloned())
        .or_else(|| discovered.first().cloned())
        .unwrap_or_else(crate::probe::missing_binary);
    let chosen = crate::graphics::as_chosen(chosen, settings);
    (discovered, chosen)
}

pub fn llama_root(data_dir: &Path) -> PathBuf {
    data_dir.join("llama.cpp")
}

pub fn managed_from_settings(settings: &Value) -> Option<ManagedBuild> {
    settings
        .get("managedBuild")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
}

pub fn remember_managed_build(
    settings: &crate::settings::SettingsStore,
    tag: &str,
    backend: &str,
    llama_path: &str,
    digest: &str,
) -> Result<ManagedBuild, String> {
    let managed = ManagedBuild {
        tag: tag.into(),
        backend: backend.into(),
        path: llama_path.into(),
        digest: digest.into(),
        installed_at: iso_now(),
    };
    settings.patch(&json!({
        "binaryPath": llama_path,
        "managedBuild": managed,
    }))?;
    Ok(managed)
}

pub fn forget_managed_build(settings: &crate::settings::SettingsStore) -> Result<bool, String> {
    let current = settings.current();
    let Some(managed) = managed_from_settings(&current) else {
        return Ok(false);
    };
    let clear_path = current.get("binaryPath").and_then(Value::as_str) == Some(managed.path.as_str());
    let mut patch = json!({
        "managedBuild": null,
        "llamaUpdateOffer": null,
        "llamaRollback": null,
    });
    if clear_path {
        patch["binaryPath"] = Value::Null;
    }
    settings.patch(&patch)?;
    Ok(clear_path)
}

pub fn removal_blocked(running_path: Option<&str>, managed_path: &str) -> Option<String> {
    let running = running_path?;
    let managed_dir = Path::new(managed_path).parent()?;
    if Path::new(running).starts_with(managed_dir) {
        return Some("Stop the running server before removing this build.".into());
    }
    None
}

pub fn managed_directory(root: &Path, llama_path: &str) -> Result<PathBuf, String> {
    let path = Path::new(llama_path);
    let dir = path.parent().ok_or_else(|| "Refused to use that folder.".to_string())?;
    let name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if path.file_name().and_then(|s| s.to_str()) != Some(crate::probe::exe("llama").as_str()) || !is_managed_dir(name) {
        return Err("Refused to use that folder.".into());
    }
    let info = fs::symlink_metadata(dir).map_err(|_| "Refused to use that folder.".to_string())?;
    if info.file_type().is_symlink() || !info.is_dir() {
        return Err("Refused to use that folder.".into());
    }
    let root_real = fs::canonicalize(root).map_err(|_| "Refused to use that folder.".to_string())?;
    let dir_real = fs::canonicalize(dir).map_err(|_| "Refused to use that folder.".to_string())?;
    if dir_real.parent() != Some(root_real.as_path()) || dir_real.file_name().and_then(|s| s.to_str()) != Some(name) {
        return Err("Refused to use that folder.".into());
    }
    Ok(dir.to_path_buf())
}

pub fn delete_managed_dir(root: &Path, llama_path: &str) -> Result<(), String> {
    let dir = managed_directory(root, llama_path)?;
    fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

fn is_managed_dir(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('b') else { return false };
    let Some((num, backend)) = rest.split_once('-') else { return false };
    !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) && (backend == "vulkan" || backend == "cpu")
}

fn iso_now() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    iso_of(now.as_millis() as u64)
}

/// A UTC timestamp with millisecond precision, matching Electron's toISOString.
pub fn iso_of(ms: u64) -> String {
    let secs = ms / 1000;
    let millis = ms % 1000;
    let days = secs / 86400;
    let tod = secs % 86400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// Milliseconds since the epoch for `YYYY-MM-DDTHH:MM:SS[.sss]Z`, or None.
pub fn parse_iso(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock = clock.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let millis: i64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let ms = ((days * 86400 + hour * 3600 + minute * 60 + second) * 1000) + millis;
    u64::try_from(ms).ok()
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_downloaded_build_is_left_out_and_a_chosen_one_kept() {
        let managed = json!({ "tag": "b1200", "backend": "vulkan", "path": "/data/llama", "digest": "a", "installedAt": "2026-12-01T00:00:00.000Z" });
        let left = without_managed(json!({ "binaryPath": "/data/llama", "managedBuild": managed, "theme": "dark" }));
        assert_eq!(binary_to_probe(&left, None), None);
        assert!(managed_from_settings(&left).is_none());
        assert_eq!(left["theme"], "dark");
        let left = without_managed(json!({ "binaryPath": "/opt/chosen", "managedBuild": managed }));
        assert_eq!(binary_to_probe(&left, None).as_deref(), Some("/opt/chosen"));
    }

    #[test]
    fn explicit_path_beats_env_and_managed() {
        let settings = json!({
            "binaryPath": "/opt/chosen",
            "managedBuild": { "path": "/data/llama" }
        });
        assert_eq!(binary_to_probe(&settings, Some("/env/llama")).as_deref(), Some("/opt/chosen"));
        let settings = json!({ "managedBuild": { "path": "/data/llama" } });
        assert_eq!(binary_to_probe(&settings, Some("/env/llama")).as_deref(), Some("/env/llama"));
        assert_eq!(binary_to_probe(&settings, None).as_deref(), Some("/data/llama"));
    }
}
