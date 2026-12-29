//! Official llama.cpp builds: GitHub lookup, download, checksum, safe unpack.
//! Matches Electron's `llamaRelease.ts`. Offline mode blocks every outbound call.

use crate::perms::{set_mode, symlink};
use crate::grant::odd_name;
use crate::probe::{exe, parse_version, probe_binary, Candidate};
use crate::types::BinaryInfo;
use flate2::read::{DeflateDecoder, GzDecoder};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const MAX_ARCHIVE_BYTES: u64 = 500 * 1024 * 1024;
const RELEASE_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
const TAR_BLOCK: usize = 512;
const EXEC_MODE: u32 = 0o700;
const PRIVATE_FILE: u32 = 0o600;
const PRIVATE_DIR: u32 = 0o700;

#[derive(Debug, Clone)]
pub struct ResolvedAsset {
    pub tag: String,
    pub backend: String,
    pub name: String,
    pub url: String,
    pub size: u64,
    pub digest: String,
}

#[derive(Debug, Clone)]
pub struct InstalledBuild {
    pub tag: String,
    pub backend: String,
    pub llama_path: PathBuf,
    pub digest: String,
    pub binary: BinaryInfo,
}

pub struct ReleaseClient {
    pub api_origin: String,
    pub allow_private: bool,
    pub offline: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
}

impl ReleaseClient {
    pub fn github(offline: Arc<AtomicBool>, cancel: Arc<AtomicBool>) -> Self {
        Self {
            api_origin: "https://api.github.com".into(),
            allow_private: false,
            offline,
            cancel,
        }
    }

    pub fn resolve(&self, backend: &str, channel: &str) -> Result<ResolvedAsset, String> {
        self.guard()?;
        if backend != "vulkan" && backend != "cpu" {
            return Err("Choose the Vulkan build or the CPU build.".into());
        }
        if channel == "newest" {
            return self.resolve_newest(backend);
        }
        if channel != "pinned" {
            return Err("Choose the pinned build or the newest build.".into());
        }
        self.resolve_pinned(backend)
    }

    fn resolve_pinned(&self, backend: &str) -> Result<ResolvedAsset, String> {
        let latest = self.get_json("/repos/ggml-org/llama.cpp/releases/latest")?;
        let assets = assets_of(&latest)?;
        let pointer = assets
            .iter()
            .find(|asset| asset.0 == "nightly-tag.txt")
            .ok_or_else(|| "The latest release has no nightly-tag.txt, so the pinned build could not be chosen.".to_string())?;
        let body = self.download_small(&pointer.2, pointer.1, pointer.3.as_deref())?;
        let text = String::from_utf8_lossy(&body).trim().to_string();
        if !is_build_tag(&text) {
            return Err(format!("nightly-tag.txt contained {text:?}, which is not a build tag like b11429."));
        }
        let release = self.get_json(&format!("/repos/ggml-org/llama.cpp/releases/tags/{text}"))?;
        let tag = release.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
        if tag != text {
            return Err(format!("Release {tag} was returned for tag {text}."));
        }
        choose_asset(backend, &text, &assets_of(&release)?)
    }

    fn resolve_newest(&self, backend: &str) -> Result<ResolvedAsset, String> {
        let json = self.get_json("/repos/ggml-org/llama.cpp/releases?per_page=5")?;
        let list = json.as_array().ok_or_else(|| "Couldn't reach GitHub.".to_string())?;
        for item in list {
            if item.get("draft").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }
            let tag = item.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
            if !is_build_tag(tag) {
                continue;
            }
            return choose_asset(backend, tag, &assets_of(item)?);
        }
        Err("None of the five newest releases has a build tag like b11429.".into())
    }

    pub fn install(
        &self,
        root: &Path,
        backend: &str,
        channel: &str,
        on_progress: &dyn Fn(u64, u64),
    ) -> Result<InstalledBuild, String> {
        self.guard()?;
        require_glibc()?;
        let asset = self.resolve(backend, channel)?;
        self.install_resolved(root, &asset, on_progress)
    }

    pub fn install_resolved(
        &self,
        root: &Path,
        asset: &ResolvedAsset,
        on_progress: &dyn Fn(u64, u64),
    ) -> Result<InstalledBuild, String> {
        self.guard()?;
        require_glibc()?;
        let dest = root.join(format!("{}-{}", asset.tag, asset.backend));
        if dest.exists() {
            let llama = dest.join(exe("llama"));
            let binary = confirm_binary(&llama)?;
            if asset.backend == "vulkan" && vulkan_devices(&binary).is_empty() {
                return Err(no_vulkan_message());
            }
            return Ok(InstalledBuild {
                tag: asset.tag.clone(),
                backend: asset.backend.clone(),
                llama_path: llama,
                digest: asset.digest.clone(),
                binary,
            });
        }
        let downloads = root.join(".downloads");
        let archive = self.download(asset, &downloads, on_progress)?;
        let dir = extract_release_archive(&archive, root, &asset.tag, &asset.backend, &self.cancel)?;
        let llama = dir.join(exe("llama"));
        match confirm_binary(&llama) {
            Ok(binary) => {
                let _ = fs::remove_file(&archive);
                let _ = prune_old_builds(root, None);
                if asset.backend == "vulkan" && vulkan_devices(&binary).is_empty() {
                    return Err(no_vulkan_message());
                }
                Ok(InstalledBuild {
                    tag: asset.tag.clone(),
                    backend: asset.backend.clone(),
                    llama_path: llama,
                    digest: asset.digest.clone(),
                    binary,
                })
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&dir);
                Err(err)
            }
        }
    }

    fn download(&self, asset: &ResolvedAsset, downloads: &Path, on_progress: &dyn Fn(u64, u64)) -> Result<PathBuf, String> {
        self.guard()?;
        crate::atomic::ensure_private_dir(downloads).map_err(|e| e.to_string())?;
        let final_path = downloads.join(&asset.name);
        if file_matches(&final_path, asset.size, &asset.digest) {
            on_progress(asset.size, asset.size);
            return Ok(final_path);
        }
        let part = downloads.join(format!("{}.part", asset.name));
        let mut hasher = Sha256::new();
        let mut received = 0u64;
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part)
            .map_err(|e| e.to_string())?;
        self.stream_get(&asset.url, |chunk| {
            if self.cancel.load(Ordering::SeqCst) {
                return Err("Download cancelled.".into());
            }
            received += chunk.len() as u64;
            if received > asset.size || received > MAX_ARCHIVE_BYTES {
                return Err("The download could not be verified.".into());
            }
            hasher.update(chunk);
            file.write_all(chunk).map_err(|e| e.to_string())?;
            on_progress(received, asset.size);
            Ok(())
        })?;
        if received != asset.size {
            return Err("Couldn't reach GitHub.".into());
        }
        let hex = hex_digest(hasher.finalize());
        if hex != asset.digest {
            let _ = fs::remove_file(&part);
            return Err("The download could not be verified.".into());
        }
        drop(file);
        crate::atomic::rename(&part, &final_path).map_err(|e| e.to_string())?;
        on_progress(asset.size, asset.size);
        Ok(final_path)
    }

    fn download_small(&self, url: &str, size: u64, digest: Option<&str>) -> Result<Vec<u8>, String> {
        let digest = digest.ok_or_else(|| "The download could not be verified. The release asset has no sha256 digest.".to_string())?;
        let digest = parse_digest(digest).ok_or_else(|| "The download could not be verified.".to_string())?;
        let mut body = Vec::new();
        self.stream_get(url, |chunk| {
            body.extend_from_slice(chunk);
            if body.len() as u64 > size {
                return Err("The download could not be verified.".into());
            }
            Ok(())
        })?;
        if body.len() as u64 != size || sha256_hex(&body) != digest {
            return Err("The download could not be verified.".into());
        }
        Ok(body)
    }

    fn get_json(&self, path: &str) -> Result<serde_json::Value, String> {
        let url = format!("{}{path}", self.api_origin.trim_end_matches('/'));
        let mut body = Vec::new();
        self.stream_get(&url, |chunk| {
            body.extend_from_slice(chunk);
            if body.len() > 2 * 1024 * 1024 {
                return Err("Couldn't reach GitHub.".into());
            }
            Ok(())
        })?;
        serde_json::from_slice(&body).map_err(|_| "Couldn't reach GitHub.".into())
    }

    fn stream_get(&self, url: &str, mut on_chunk: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
        self.guard()?;
        let mut current = url.to_string();
        for hop in 0..=5 {
            self.assert_url(&current)?;
            let client = reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(60))
                .user_agent(format!("Lowerbeam/{}", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|_| "Couldn't reach GitHub.".to_string())?;
            let mut req = client.get(&current).header("accept", "application/octet-stream");
            if current.starts_with(&self.api_origin) {
                req = req
                    .header("accept", "application/vnd.github+json")
                    .header("x-github-api-version", "2022-11-28");
            }
            let mut response = req.send().map_err(|_| "Couldn't reach GitHub.".to_string())?;
            let status = response.status();
            if status.is_redirection() {
                if hop == 5 {
                    return Err("Stopped after 5 redirects.".into());
                }
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| "Refused a redirect: it had no location.".to_string())?;
                current = url::Url::parse(&current)
                    .and_then(|base| base.join(location))
                    .map_err(|_| "Refused a redirect.".to_string())?
                    .to_string();
                continue;
            }
            if status.as_u16() == 403 || status.as_u16() == 429 {
                return Err(format!("GitHub refused the request (HTTP {}).", status.as_u16()));
            }
            if !status.is_success() {
                return Err(format!("Couldn't reach GitHub (HTTP {}).", status.as_u16()));
            }
            let mut buf = [0u8; 64 * 1024];
            loop {
                if self.cancel.load(Ordering::SeqCst) {
                    return Err("Download cancelled.".into());
                }
                if self.offline.load(Ordering::SeqCst) {
                    return Err(crate::network::OFFLINE_MESSAGE.into());
                }
                let n = response.read(&mut buf).map_err(|_| "Couldn't reach GitHub.".to_string())?;
                if n == 0 {
                    return Ok(());
                }
                on_chunk(&buf[..n])?;
            }
        }
        Err("Stopped after 5 redirects.".into())
    }

    fn assert_url(&self, url: &str) -> Result<(), String> {
        let parsed = url::Url::parse(url).map_err(|_| "Refused a download URL that is not a URL.".to_string())?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("Refused a URL that contains credentials.".into());
        }
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if self.allow_private && (parsed.scheme() == "http") && crate::local::is_loopback_host(&host) {
            return Ok(());
        }
        if parsed.scheme() != "https" {
            return Err(format!("Refused {}://{host}. GitHub is contacted over HTTPS only.", parsed.scheme()));
        }
        if !RELEASE_HOSTS.iter().any(|allowed| *allowed == host) && !self.allow_private {
            return Err(format!("Refused {host}. Only GitHub release hosts are contacted."));
        }
        if let Some(ip) = parsed.host_str().and_then(|h| h.parse::<std::net::IpAddr>().ok()) {
            if !self.allow_private && blocked_ip(ip) {
                return Err(format!("Refused {ip}: it is not a public GitHub address."));
            }
        }
        Ok(())
    }

    fn guard(&self) -> Result<(), String> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(crate::network::OFFLINE_MESSAGE.into());
        }
        if self.cancel.load(Ordering::SeqCst) {
            return Err("Download cancelled.".into());
        }
        Ok(())
    }
}

fn blocked_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v) => {
            v.is_loopback() || v.is_private() || v.is_link_local() || v.is_unspecified() || v.is_multicast()
        }
        std::net::IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || v.is_multicast(),
    }
}

type AssetTuple = (String, u64, String, Option<String>);

fn assets_of(release: &serde_json::Value) -> Result<Vec<AssetTuple>, String> {
    let assets = release
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Couldn't reach GitHub.".to_string())?;
    let mut out = Vec::new();
    for item in assets {
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let url = item
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let digest = item.get("digest").and_then(|v| v.as_str()).map(str::to_string);
        if !name.is_empty() {
            out.push((name, size, url, digest));
        }
    }
    Ok(out)
}

/// The official build for this system. Windows gets a zip.
fn asset_name(backend: &str, tag: &str) -> String {
    let kind = match (cfg!(windows), backend == "vulkan") {
        (true, true) => "win-vulkan-x64.zip",
        (true, false) => "win-cpu-x64.zip",
        (false, true) => "ubuntu-vulkan-x64.tar.gz",
        (false, false) => "ubuntu-x64.tar.gz",
    };
    format!("llama-{tag}-bin-{kind}")
}

pub fn choose_asset(backend: &str, tag: &str, assets: &[AssetTuple]) -> Result<ResolvedAsset, String> {
    if !is_build_tag(tag) {
        return Err(format!("The release tag {tag} is not a build tag like b11429."));
    }
    let wanted = asset_name(backend, tag);
    let matches: Vec<&AssetTuple> = assets.iter().filter(|asset| asset.0 == wanted).collect();
    if matches.len() != 1 {
        return Err(format!("Release {tag} has no {backend} asset named {wanted}."));
    }
    let asset = matches[0];
    let digest = asset
        .3
        .as_deref()
        .and_then(parse_digest)
        .ok_or_else(|| "The download could not be verified. The release asset has no sha256 digest.".to_string())?;
    if asset.1 < 1 || asset.1 > MAX_ARCHIVE_BYTES {
        return Err(format!("The archive is {} bytes, over the 500 MB limit.", asset.1));
    }
    if asset.2.is_empty() {
        return Err(format!("Release {tag} asset {} has no download URL.", asset.0));
    }
    Ok(ResolvedAsset {
        tag: tag.into(),
        backend: backend.into(),
        name: asset.0.clone(),
        url: asset.2.clone(),
        size: asset.1,
        digest,
    })
}

fn parse_digest(digest: &str) -> Option<String> {
    let hex = digest.trim().strip_prefix("sha256:")?;
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn is_build_tag(tag: &str) -> bool {
    tag.starts_with('b') && tag.len() > 1 && tag[1..].chars().all(|c| c.is_ascii_digit())
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_digest(Sha256::digest(bytes))
}

fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn file_matches(path: &Path, size: u64, digest: &str) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else { return false };
    if !meta.is_file() || meta.len() != size {
        return false;
    }
    let Ok(bytes) = fs::read(path) else { return false };
    sha256_hex(&bytes) == digest
}

fn confirm_binary(path: &Path) -> Result<BinaryInfo, String> {
    let text = crate::probe::capture(&path.to_string_lossy(), &["--version".into()]).unwrap_or_default();
    if let Some(line) = text.lines().find(|line| line.contains("error while loading shared libraries")) {
        return Err(missing_library(line, &fs::read_to_string("/etc/os-release").unwrap_or_default()));
    }
    // Windows shows nothing for a missing library, only a number as it ends.
    if cfg!(windows) && text.trim().is_empty() {
        return Err("llama.cpp could not start. It needs the Microsoft Visual C++ Redistributable (x64): install it from Microsoft and try again. If it is installed, check that your antivirus has not blocked llama.exe.".into());
    }
    if parse_version(&text) == "unknown" {
        return Err("The build did not report a version. Use your own build.".into());
    }
    probe_binary(&Candidate {
        path: path.to_string_lossy().into_owned(),
        kind: "unified".into(),
    })
}

/// What to do about a library the system does not have. The official builds
/// need OpenSSL 3, and Arch and Fedora 45 come with OpenSSL 4 alone.
fn missing_library(line: &str, os_release: &str) -> String {
    let library = line.split("shared libraries: ").nth(1).and_then(|rest| rest.split(':').next()).unwrap_or("").trim();
    let system: Vec<&str> = os_release
        .lines()
        .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
        .flat_map(|ids| ids.trim_matches('"').split_whitespace())
        .collect();
    let is = |id: &str| system.iter().any(|s| s.starts_with(id));
    let openssl = matches!(library, "libssl.so.3" | "libcrypto.so.3");
    let install = match library {
        _ if openssl && is("arch") => "sudo pacman -S openssl-3",
        _ if openssl && is("fedora") => "sudo dnf install openssl3-libs",
        _ if openssl && (is("debian") || is("ubuntu")) => "sudo apt install libssl3",
        _ if openssl && (is("suse") || is("opensuse")) => "sudo zypper install libopenssl3",
        _ => "",
    };
    let what = if openssl { format!("OpenSSL 3 ({library})") } else { format!("the library {library}") };
    if install.is_empty() {
        format!("llama.cpp needs {what}, which is not on this system. Install it and try again, or use your own build.")
    } else {
        format!("llama.cpp needs {what}, which is not on this system. Run this in a terminal, then try again: {install}")
    }
}

pub fn vulkan_devices(binary: &BinaryInfo) -> Vec<String> {
    binary
        .devices
        .iter()
        .filter(|device| device.id.starts_with("Vulkan") && device.id[6..].chars().all(|c| c.is_ascii_digit()))
        .map(|device| device.id.clone())
        .collect()
}

pub fn no_vulkan_message() -> String {
    if cfg!(windows) {
        return "No Vulkan GPU was found. Without a graphics card, as in most virtual machines, choose the CPU build. With one, install the newest driver from its maker (NVIDIA, AMD or Intel) and try again.".into();
    }
    "No Vulkan GPU was found. Without a graphics card, as in most virtual machines, choose the CPU build. With one, install its Vulkan driver and try again (Fedora: vulkan-loader and mesa-vulkan-drivers. Debian or Ubuntu: libvulkan1 and mesa-vulkan-drivers. NVIDIA: the proprietary driver.)".into()
}

fn require_glibc() -> Result<(), String> {
    // Git for Windows has an `ldd` too, which says nothing about llama.cpp.
    if cfg!(windows) {
        return Ok(());
    }
    if let Some(version) = glibc_runtime() {
        if glibc_older_than(&version, "2.34") {
            return Err(format!(
                "The official build needs glibc 2.34 or newer (this system has {version}). Use your own build."
            ));
        }
    }
    Ok(())
}

pub fn glibc_runtime() -> Option<String> {
    let output = std::process::Command::new("ldd").arg("--version").output().ok()?;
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

pub fn glibc_older_than(runtime: &str, minimum: &str) -> bool {
    let parse = |text: &str| {
        let mut parts = text.split('.');
        Some((parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?))
    };
    match (parse(runtime), parse(minimum)) {
        (Some(got), Some(need)) => got < need,
        _ => false,
    }
}

/// Unpack a verified `.tar.gz` or `.zip` into `<root>/<tag>-<backend>`.
pub fn extract_release_archive(
    archive: &Path,
    root: &Path,
    tag: &str,
    backend: &str,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    if !is_build_tag(tag) {
        return Err(format!("The release tag {tag} is not a build tag like b11429."));
    }
    let dest = root.join(format!("{tag}-{backend}"));
    if dest.exists() {
        return Err(format!("{tag}-{backend} already exists, so it was left in place."));
    }
    crate::atomic::ensure_private_dir(root).map_err(|e| e.to_string())?;
    let temp = root.join(format!(".extract-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp);
    crate::atomic::ensure_private_dir(&temp).map_err(|e| e.to_string())?;
    let zipped = archive.extension().is_some_and(|end| end == "zip");
    let result = if zipped { unpack_zip(archive, &temp, tag, cancel) } else { unpack_tar_gz(archive, &temp, tag, cancel) };
    match result {
        Ok(()) => {
            let staged = temp.join(format!("llama-{tag}"));
            if !staged.is_dir() {
                let _ = fs::remove_dir_all(&temp);
                return Err("Archive entry is not safe to extract: the archive has no llama binary.".into());
            }
            crate::atomic::rename(&staged, &dest).map_err(|e| e.to_string())?;
            let _ = fs::remove_dir_all(&temp);
            Ok(dest)
        }
        Err(err) => {
            let _ = fs::remove_dir_all(&temp);
            Err(err)
        }
    }
}

/// The Windows builds: every file at the top of the zip, with no folder around
/// them. The list at the end of the zip is what counts, as for every unzipper.
fn unpack_zip(archive: &Path, temp: &Path, tag: &str, cancel: &AtomicBool) -> Result<(), String> {
    let data = fs::read(archive).map_err(|e| e.to_string())?;
    let root_name = format!("llama-{tag}");
    ensure_extract_dir(temp, &root_name)?;
    let mut unpacked = 0u64;
    let mut used = std::collections::HashSet::new();
    for entry in zip_entries(&data).ok_or("The archive ended before it was complete.")? {
        if cancel.load(Ordering::SeqCst) {
            return Err("Download cancelled.".into());
        }
        let name = &entry.name;
        let refused = |why: &str| Err(format!("Archive entry {name} is not safe to extract{why}."));
        let Some(parts) = safe_parts(name).filter(|parts| !parts.iter().any(|part| odd_name(part) || part.contains(':'))) else {
            return refused("");
        };
        // Windows takes names that differ only in case for one file.
        let rel = format!("{root_name}/{}", parts.join("/"));
        if !used.insert(rel.to_lowercase()) {
            return refused("");
        }
        if entry.is_link {
            return refused(": it is a symlink");
        }
        if name.ends_with('/') {
            ensure_extract_dir(temp, &rel)?;
            continue;
        }
        unpacked += entry.size as u64;
        if unpacked > MAX_ARCHIVE_BYTES {
            return Err("Archive entry is not safe to extract: the archive unpacks to more than 500 MB.".into());
        }
        let body = match (entry.encrypted, entry.method) {
            (false, 0) => entry.packed.to_vec(),
            (false, 8) => {
                let mut body = Vec::with_capacity(entry.size as usize);
                // One byte more than it says, to notice when there is more.
                let read = DeflateDecoder::new(entry.packed).take(entry.size as u64 + 1).read_to_end(&mut body);
                read.map_err(|_| "The download could not be verified.".to_string())?;
                body
            }
            _ => return refused(": it is packed in a way that is not known here"),
        };
        let mut sum = flate2::Crc::new();
        sum.update(&body);
        if body.len() != entry.size as usize || sum.sum() != entry.crc {
            return Err("The download could not be verified.".into());
        }
        if let Some((parent, _)) = rel.rsplit_once('/') {
            ensure_extract_dir(temp, parent)?;
        }
        let dest = temp.join(&rel);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&dest).map_err(|e| e.to_string())?;
        file.write_all(&body).map_err(|e| e.to_string())?;
        set_mode(&dest, EXEC_MODE).map_err(|e| e.to_string())?;
    }
    if !used.contains(&format!("{root_name}/llama.exe")) {
        return Err("Archive entry llama.exe is not safe to extract: the archive has no llama binary.".into());
    }
    Ok(())
}

struct ZipEntry<'a> {
    name: String,
    packed: &'a [u8],
    size: u32,
    crc: u32,
    method: u16,
    encrypted: bool,
    is_link: bool,
}

/// What a zip holds, or none when it is cut off or is of the kind made for
/// more than 4 GB, which no build is.
fn zip_entries(data: &[u8]) -> Option<Vec<ZipEntry<'_>>> {
    let short = |at: usize| Some(u16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?));
    // The end record is last but for a comment of at most 65535 bytes.
    let last = data.len().checked_sub(22)?;
    let end = (last.saturating_sub(65535)..=last).rev().find(|at| data[*at..].starts_with(b"PK\x05\x06"))?;
    let mut at = long(end + 16)? as usize;
    let mut entries = Vec::new();
    for _ in 0..short(end + 10)? {
        if !data.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let name_len = short(at + 28)? as usize;
        let name = String::from_utf8_lossy(data.get(at + 46..at + 46 + name_len)?).into_owned();
        let head = long(at + 42)? as usize;
        if !data.get(head..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let start = head + 30 + short(head + 26)? as usize + short(head + 28)? as usize;
        entries.push(ZipEntry {
            name,
            packed: data.get(start..start.checked_add(long(at + 20)? as usize)?)?,
            size: long(at + 24)?,
            crc: long(at + 16)?,
            method: short(at + 10)?,
            encrypted: short(at + 8)? & 1 != 0,
            is_link: (long(at + 38)? >> 16) & 0o170000 == 0o120000,
        });
        at += 46 + name_len + short(at + 30)? as usize + short(at + 32)? as usize;
    }
    Some(entries)
}

fn unpack_tar_gz(archive: &Path, temp: &Path, tag: &str, cancel: &AtomicBool) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| e.to_string())?;
    let mut decoder = GzDecoder::new(file);
    let mut data = Vec::new();
    decoder.read_to_end(&mut data).map_err(|_| "The download could not be verified.".to_string())?;
    unpack_tar(&data, temp, tag, cancel)
}

pub fn unpack_tar(data: &[u8], temp: &Path, tag: &str, cancel: &AtomicBool) -> Result<(), String> {
    let root_name = format!("llama-{tag}");
    let mut offset = 0usize;
    let mut unpacked = 0u64;
    let mut files = std::collections::HashSet::new();
    let mut used = std::collections::HashSet::new();
    let mut links: Vec<(String, String, String)> = Vec::new();
    let mut link_target = std::collections::HashMap::new();
    let mut long_name: Option<String> = None;
    let mut long_link: Option<String> = None;

    while offset + TAR_BLOCK <= data.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err("Download cancelled.".into());
        }
        let header = &data[offset..offset + TAR_BLOCK];
        offset += TAR_BLOCK;
        if header.iter().all(|b| *b == 0) {
            break;
        }
        if !is_ustar(header) {
            return Err("Archive entry is not safe to extract: its header is not ustar.".into());
        }
        if !checksum_ok(header) {
            return Err("Archive entry is not safe to extract: its header checksum does not match.".into());
        }
        let ty = header[156] as char;
        let size = tar_number(&header[124..136])?;
        if size < 0 || unpacked + size as u64 > MAX_ARCHIVE_BYTES {
            return Err("Archive entry is not safe to extract: the archive unpacks to more than 500 MB.".into());
        }
        let raw_name = cstring(&header[0..100]);
        let prefix = cstring(&header[345..500]);
        let raw_link = cstring(&header[157..257]);
        let body_len = size as usize;
        if offset + body_len > data.len() {
            return Err("The archive ended before it was complete.".into());
        }
        let body = &data[offset..offset + body_len];
        offset += body_len;
        let pad = (TAR_BLOCK - (body_len % TAR_BLOCK)) % TAR_BLOCK;
        offset += pad;
        unpacked += size as u64;

        if ty == 'L' {
            long_name = Some(gnu_text(body));
            continue;
        }
        if ty == 'K' {
            long_link = Some(gnu_text(body));
            continue;
        }
        if ty == 'x' || ty == 'g' {
            continue;
        }
        let header_name = if prefix.is_empty() {
            raw_name
        } else {
            format!("{prefix}/{raw_name}")
        };
        let name = long_name.take().unwrap_or(header_name);
        let linkname = long_link.take().unwrap_or(raw_link);
        if ty != '0' && ty != '\0' && ty != '5' && ty != '2' {
            return Err(format!(
                "Archive entry {name} is not safe to extract: type {ty} is not a file, directory or symlink."
            ));
        }
        let parts = safe_parts(&name).ok_or_else(|| format!("Archive entry {name} is not safe to extract."))?;
        if parts[0] != root_name || (parts.len() == 1 && ty != '5') {
            return Err(format!("Archive entry {name} is not safe to extract."));
        }
        let mode = tar_number(&header[100..108]).unwrap_or(0) as u32;
        if (ty == '0' || ty == '\0' || ty == '5') && (mode & 0o6000) != 0 {
            return Err(format!("Archive entry {name} is not safe to extract: it has a setuid or setgid bit."));
        }
        let rel = parts.join("/");
        if ty == '5' {
            if !used.insert(rel.clone()) {
                return Err(format!("Archive entry {name} is not safe to extract."));
            }
            ensure_extract_dir(temp, &rel)?;
            continue;
        }
        if ty == '2' {
            let target = plain_name(&linkname)
                .ok_or_else(|| format!("Archive entry {name} is not safe to extract: its symlink leaves the folder."))?;
            if !used.insert(rel.clone()) {
                return Err(format!("Archive entry {name} is not safe to extract."));
            }
            links.push((rel.clone(), target.clone(), name));
            link_target.insert(rel, target);
            continue;
        }
        if !used.insert(rel.clone()) {
            return Err(format!("Archive entry {name} is not safe to extract."));
        }
        if let Some(parent) = Path::new(&rel).parent() {
            ensure_extract_dir(temp, &parent.to_string_lossy())?;
        }
        let dest = temp.join(&rel);
        if dest.exists() {
            return Err(format!("Archive entry {name} is not safe to extract."));
        }
        let written = if mode & 0o111 != 0 { EXEC_MODE } else { PRIVATE_FILE };
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
            .map_err(|e| e.to_string())?;
        file.write_all(body).map_err(|e| e.to_string())?;
        set_mode(&dest, written).map_err(|e| e.to_string())?;
        files.insert(rel);
    }

    for (rel, target, entry) in &links {
        let dir = Path::new(rel).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        if !resolves_to_file(&dir, target, &link_target, &files) {
            return Err(format!("Archive entry {entry} is not safe to extract: its symlink leaves the folder."));
        }
    }
    if !files.contains(&format!("{root_name}/llama")) {
        return Err(format!("Archive entry {root_name}/llama is not safe to extract: the archive has no llama binary."));
    }
    for (rel, target, _) in links {
        if let Some(parent) = Path::new(&rel).parent() {
            ensure_extract_dir(temp, &parent.to_string_lossy())?;
        }
        symlink(&target, temp.join(&rel)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn resolves_to_file(
    dir: &str,
    target: &str,
    links: &std::collections::HashMap<String, String>,
    files: &std::collections::HashSet<String>,
) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut current = target.to_string();
    loop {
        if !seen.insert(current.clone()) {
            return false;
        }
        let rel = if dir.is_empty() { current.clone() } else { format!("{dir}/{current}") };
        if files.contains(&rel) {
            return true;
        }
        match links.get(&rel) {
            Some(next) => current = next.clone(),
            None => return false,
        }
    }
}

fn ensure_extract_dir(root: &Path, rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Ok(());
    }
    let mut current = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err("Archive entry is not safe to extract.".into());
        }
        current.push(part);
        if current.exists() {
            let info = fs::symlink_metadata(&current).map_err(|e| e.to_string())?;
            if info.file_type().is_symlink() {
                return Err(format!("Archive entry {rel} is not safe to extract: it would follow a symlink."));
            }
            if !info.is_dir() {
                return Err(format!("Archive entry {rel} is not safe to extract: a parent is not a directory."));
            }
        } else {
            fs::create_dir(&current).map_err(|e| e.to_string())?;
            set_mode(&current, PRIVATE_DIR).ok();
        }
    }
    Ok(())
}

fn safe_parts(raw: &str) -> Option<Vec<String>> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') || raw.starts_with('/') {
        return None;
    }
    let trimmed = raw.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return None;
    }
    let parts: Vec<String> = trimmed
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_string)
        .collect();
    if parts.is_empty() || parts.iter().any(|part| part == "..") {
        return None;
    }
    Some(parts)
}

fn plain_name(link: &str) -> Option<String> {
    if link.is_empty() || link.contains('/') || link.contains('\\') || link.contains('\0') || link == "." || link == ".." {
        None
    } else {
        Some(link.to_string())
    }
}

fn is_ustar(header: &[u8]) -> bool {
    header.len() >= 263 && &header[257..262] == b"ustar" && (header[262] == 0 || header[262] == b' ')
}

fn checksum_ok(header: &[u8]) -> bool {
    let recorded = cstring(&header[148..156]);
    let recorded = recorded.trim();
    if recorded.is_empty() || !recorded.chars().all(|c| ('0'..='7').contains(&c)) {
        return false;
    }
    let mut sum = 0u32;
    for (i, byte) in header.iter().enumerate() {
        sum += if (148..156).contains(&i) { 32 } else { *byte as u32 };
    }
    u32::from_str_radix(recorded, 8).ok() == Some(sum)
}

fn cstring(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn gnu_text(body: &[u8]) -> String {
    let mut end = body.len();
    while end > 0 && body[end - 1] == 0 {
        end -= 1;
    }
    String::from_utf8_lossy(&body[..end]).into_owned()
}

fn tar_number(field: &[u8]) -> Result<i64, String> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        return Err("Archive entry is not safe to extract: it is larger than 500 MB.".into());
    }
    let text = String::from_utf8_lossy(field).replace('\0', " ");
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    if !text.chars().all(|c| ('0'..='7').contains(&c)) {
        return Err("Archive entry is not safe to extract: its header is not ustar.".into());
    }
    i64::from_str_radix(text, 8).map_err(|_| "Archive entry is not safe to extract: its header is not ustar.".into())
}

pub fn prune_old_builds(root: &Path, running: Option<&Path>) -> Result<Vec<String>, String> {
    let Ok(entries) = fs::read_dir(root) else { return Ok(Vec::new()) };
    let mut builds = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let info = match fs::symlink_metadata(entry.path()) {
            Ok(info) => info,
            Err(_) => continue,
        };
        if info.file_type().is_symlink() || !info.is_dir() {
            continue;
        }
        if let Some(num) = managed_build_number(&name) {
            builds.push((name, num, entry.path()));
        }
    }
    let mut keep = std::collections::HashSet::new();
    if let Some(running) = running {
        if let Ok(real) = fs::canonicalize(running) {
            if let Ok(root_real) = fs::canonicalize(root) {
                if let Ok(rel) = real.strip_prefix(&root_real) {
                    if let Some(top) = rel.iter().next() {
                        keep.insert(top.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    let mut ranked = builds.clone();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (name, _, _) in &ranked {
        if keep.len() >= 2 {
            break;
        }
        keep.insert(name.clone());
    }
    let mut removed = Vec::new();
    for (name, _, path) in builds {
        if keep.contains(&name) {
            continue;
        }
        fs::remove_dir_all(path).map_err(|e| e.to_string())?;
        removed.push(name);
    }
    removed.sort();
    Ok(removed)
}

fn managed_build_number(name: &str) -> Option<u32> {
    let rest = name.strip_prefix('b')?;
    let (num, backend) = rest.split_once('-')?;
    if backend != "vulkan" && backend != "cpu" {
        return None;
    }
    num.parse().ok()
}

/// Test helper: a GNU ustar header.
#[cfg(test)]
pub fn tar_header(name: &str, mode: u32, size: u64, ty: char, linkname: &str) -> Vec<u8> {
    let mut buf = vec![0u8; 512];
    let name_bytes = name.as_bytes();
    buf[..name_bytes.len().min(100)].copy_from_slice(&name_bytes[..name_bytes.len().min(100)]);
    write_octal(&mut buf[100..108], mode as u64);
    write_octal(&mut buf[108..116], 0);
    write_octal(&mut buf[116..124], 0);
    write_octal(&mut buf[124..136], size);
    write_octal(&mut buf[136..148], 0);
    buf[148..156].fill(b' ');
    buf[156] = ty as u8;
    let link = linkname.as_bytes();
    buf[157..157 + link.len().min(100)].copy_from_slice(&link[..link.len().min(100)]);
    buf[257..263].copy_from_slice(b"ustar ");
    buf[263] = b' ';
    let mut sum = 0u32;
    for byte in &buf {
        sum += *byte as u32;
    }
    let chk = format!("{sum:06o}");
    buf[148..154].copy_from_slice(chk.as_bytes());
    buf[154] = 0;
    buf[155] = b' ';
    buf
}

#[cfg(test)]
fn write_octal(field: &mut [u8], value: u64) {
    let digits = field.len().saturating_sub(1);
    let text = format!("{value:0digits$o}");
    let bytes = text.as_bytes();
    let copy = bytes.len().min(digits);
    field[..copy].copy_from_slice(&bytes[bytes.len() - copy..]);
    field[field.len() - 1] = 0;
}

#[cfg(test)]
pub fn tar_gz_from_items(items: &[TarItem]) -> Vec<u8> {
    let mut raw = Vec::new();
    for item in items {
        let body = item.body.as_deref().unwrap_or(&[]);
        let structural = matches!(item.ty, '5' | '2' | '1' | '6');
        let size = if structural { 0 } else { body.len() as u64 };
        raw.extend(tar_header(&item.name, item.mode, size, item.ty, item.linkname.as_deref().unwrap_or("")));
        if !structural && !body.is_empty() {
            raw.extend_from_slice(body);
            let pad = (512 - (body.len() % 512)) % 512;
            raw.extend(std::iter::repeat(0).take(pad));
        }
    }
    raw.extend(std::iter::repeat(0).take(1024));
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&raw).unwrap();
    encoder.finish().unwrap()
}

#[cfg(test)]
pub struct TarItem {
    pub name: String,
    pub ty: char,
    pub mode: u32,
    pub body: Option<Vec<u8>>,
    pub linkname: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn llama_script() -> Vec<u8> {
        b"#!/bin/sh\necho version: test\n".to_vec()
    }

    #[test]
    fn unpacks_a_safe_archive_and_rejects_zip_slip() {
        let dir = std::env::temp_dir().join(format!("lb-tar-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("ok.tar.gz");
        fs::write(
            &archive,
            tar_gz_from_items(&[
                TarItem { name: "llama-b1/".into(), ty: '5', mode: 0o755, body: None, linkname: None },
                TarItem { name: "llama-b1/llama".into(), ty: '0', mode: 0o755, body: Some(llama_script()), linkname: None },
            ]),
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        let dest = extract_release_archive(&archive, &dir, "b1", "cpu", &cancel).unwrap();
        assert!(dest.join("llama").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dest.join("llama")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }

        let bad = dir.join("bad.tar.gz");
        fs::write(
            &bad,
            tar_gz_from_items(&[TarItem {
                name: "llama-b1/../../leak-dotdot.txt".into(),
                ty: '0',
                mode: 0o644,
                body: Some(b"x".to_vec()),
                linkname: None,
            }]),
        )
        .unwrap();
        let err = extract_release_archive(&bad, &dir, "b2", "cpu", &cancel).unwrap_err();
        assert!(err.contains("not safe"), "{err}");
        assert!(!dir.join("leak-dotdot.txt").exists());

        let hard = dir.join("hard.tar.gz");
        fs::write(
            &hard,
            tar_gz_from_items(&[TarItem {
                name: "llama-b1/llama".into(),
                ty: '1',
                mode: 0o755,
                body: None,
                linkname: Some("llama".into()),
            }]),
        )
        .unwrap();
        let err = extract_release_archive(&hard, &dir, "b3", "cpu", &cancel).unwrap_err();
        assert!(err.contains("not a file, directory or symlink"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A zip of `items`, each with the Unix mode its maker recorded.
    fn zip_of(items: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, body, mode) in items {
            let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            packer.write_all(body).unwrap();
            let packed = packer.finish().unwrap();
            let mut sum = flate2::Crc::new();
            sum.update(body);
            let mut shared = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
            for n in [sum.sum(), packed.len() as u32, body.len() as u32, name.len() as u32] {
                shared.extend(n.to_le_bytes());
            }
            list.extend(b"PK\x01\x02\x14\x03");
            list.extend(&shared);
            list.extend([0; 6]);
            list.extend((mode << 16).to_le_bytes());
            list.extend((out.len() as u32).to_le_bytes());
            list.extend(name.as_bytes());
            out.extend(b"PK\x03\x04");
            out.extend(&shared);
            out.extend(name.as_bytes());
            out.extend(&packed);
        }
        let start = out.len() as u32;
        out.extend(&list);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([(items.len() as u16).to_le_bytes(), (items.len() as u16).to_le_bytes()].concat());
        out.extend((list.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn unpacks_a_windows_zip_and_nothing_outside_its_folder() {
        let dir = std::env::temp_dir().join(format!("lb-zip-{}", crate::conversations::uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        let cancel = AtomicBool::new(false);
        let unpack = |tag: &str, data: &[u8]| {
            let archive = dir.join(format!("{tag}.zip"));
            fs::write(&archive, data).unwrap();
            extract_release_archive(&archive, &dir, tag, "cpu", &cancel)
        };
        let big = b"library ".repeat(5000);
        let good = zip_of(&[("llama.exe", b"program", 0), ("ggml.dll", &big, 0o100644), ("licenses/MIT.txt", b"free", 0)]);
        let dest = unpack("b1", &good).unwrap();
        assert_eq!(fs::read(dest.join("ggml.dll")).unwrap(), big);
        assert_eq!(fs::read(dest.join("licenses/MIT.txt")).unwrap(), b"free");
        assert_eq!(dest, dir.join("b1-cpu"));

        let with = |name: &str, mode: u32| zip_of(&[("llama.exe", b"program", 0), (name, b"x", mode)]);
        for name in ["../leak.txt", "a/../../leak.txt", "/leak.txt", r"..\leak.txt", "C:/leak.txt", "C:leak.txt", "a.dll:hidden", "LLAMA.EXE"] {
            assert!(unpack("b2", &with(name, 0)).unwrap_err().contains("not safe"), "{name}");
        }
        assert!(unpack("b2", &with("link.dll", 0o120777)).unwrap_err().contains("symlink"));
        assert!(unpack("b2", &zip_of(&[("other.exe", b"x", 0)])).unwrap_err().contains("no llama binary"));
        for cut in [0, 10, good.len() / 2, good.len() - 1] {
            assert!(unpack("b2", &good[..cut]).is_err(), "cut at {cut}");
        }
        let mut wrong = good.clone();
        wrong[14] ^= 1;
        let listed = wrong.windows(4).position(|four| four == b"PK\x01\x02").unwrap();
        wrong[listed + 16] ^= 1;
        assert!(unpack("b2", &wrong).unwrap_err().contains("could not be verified"));
        assert!(!dir.join("b2-cpu").exists() && !dir.join("leak.txt").exists());
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with(".extract")).collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_library_is_named_with_how_to_install_it() {
        let line = "/x/llama: error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory";
        let says = |os: &str| missing_library(line, os);
        assert!(says("NAME=\"Arch Linux\"\nID=arch\n").ends_with("sudo pacman -S openssl-3"));
        assert!(says("ID=manjaro\nID_LIKE=arch\n").ends_with("sudo pacman -S openssl-3"));
        assert!(says("ID=fedora\nVERSION_ID=45\n").ends_with("sudo dnf install openssl3-libs"));
        assert!(says("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n").ends_with("sudo zypper install libopenssl3"));
        assert!(says("").contains("needs OpenSSL 3 (libssl.so.3)"));
        let other = missing_library("llama: error while loading shared libraries: libgomp.so.1: cannot open", "ID=arch\n");
        assert!(other.contains("the library libgomp.so.1") && !other.contains("pacman"), "{other}");
    }

    #[test]
    fn offline_guard_blocks_resolve() {
        let client = ReleaseClient {
            api_origin: "https://api.github.com".into(),
            allow_private: false,
            offline: Arc::new(AtomicBool::new(true)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let err = client.resolve("vulkan", "pinned").unwrap_err();
        assert!(err.contains("Offline"), "{err}");
    }

    #[test]
    fn choose_asset_requires_digest_and_exact_name() {
        let assets = vec![(
            asset_name("vulkan", "b1"),
            12,
            "https://github.com/x".into(),
            Some(format!("sha256:{}", "a".repeat(64))),
        )];
        let chosen = choose_asset("vulkan", "b1", &assets).unwrap();
        assert_eq!(chosen.digest, "a".repeat(64));
        assert!(choose_asset("cpu", "b1", &assets).is_err());
    }
}
