//! File modes, no-follow opens and links, on a system without mode bits.
//!
//! The app's data is kept from other accounts by the permissions a user
//! profile already passes on to what is made inside it. So a mode is accepted
//! and ignored here, and reads back as the owner's alone.

use std::fs;
use std::io;
use std::os::windows::fs::{symlink_dir, symlink_file};
use std::path::Path;

/// The mode bits a file here stands for.
pub fn mode_of(meta: &fs::Metadata) -> u32 {
    if meta.is_dir() {
        0o700
    } else {
        0o600
    }
}

/// Still an error when there is nothing at `path`, as on Unix.
pub fn set_mode(path: impl AsRef<Path>, _: u32) -> io::Result<()> {
    fs::metadata(path).map(|_| ())
}

pub fn set_open_mode(_: &fs::File, _: u32) -> io::Result<()> {
    Ok(())
}

/// Whether a file may be run. Its name says that here, not a mode.
pub fn may_run(_: &fs::Metadata) -> bool {
    true
}

/// Remove a link, and not what it points to. A link to a folder is removed the
/// way a folder is.
pub fn remove_link(path: &Path) -> io::Result<()> {
    fs::remove_file(path).or_else(|_| fs::remove_dir(path))
}

/// Whether a refusal means the modes are in the way. Here it means that a file
/// is still open, and waiting helps.
pub fn refused_by_mode(_: &io::Error) -> bool {
    false
}

/// Whether a rename was refused only because a file is open. A virus scanner
/// reading what was just written is enough.
pub fn in_use(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied
}

/// Never write through a link that sits where the file should be.
pub trait NoFollow {
    fn no_follow(&mut self) -> &mut Self;
}

impl NoFollow for fs::OpenOptions {
    /// The link itself is opened, not what it points to.
    fn no_follow(&mut self) -> &mut Self {
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        std::os::windows::fs::OpenOptionsExt::custom_flags(self, FILE_FLAG_OPEN_REPARSE_POINT.0)
    }
}

pub trait OpenOptionsExt {
    fn mode(&mut self, mode: u32) -> &mut Self;
}

impl OpenOptionsExt for fs::OpenOptions {
    fn mode(&mut self, _: u32) -> &mut Self {
        self
    }
}

pub trait DirBuilderExt {
    fn mode(&mut self, mode: u32) -> &mut Self;
}

impl DirBuilderExt for fs::DirBuilder {
    fn mode(&mut self, _: u32) -> &mut Self {
        self
    }
}

/// Windows makes a link to a folder and a link to a file differently, and
/// lets an ordinary account make either only in Developer Mode.
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    let (target, link) = (target.as_ref(), link.as_ref());
    let is_dir = link.parent().unwrap_or(Path::new("")).join(target).is_dir();
    let made = if is_dir { symlink_dir(target, link) } else { symlink_file(target, link) };
    made.map_err(|err| match err.raw_os_error() {
        Some(PRIVILEGE_NOT_HELD) => io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is a symlink, and Windows only lets this account make one with Developer Mode on", link.display()),
        ),
        _ => err,
    })
}
