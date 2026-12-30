//! File modes, no-follow opens and links.

use std::fs;
use std::io;
use std::path::Path;

pub use std::os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt};

/// The mode bits of `meta`, with the file-type bits on Unix.
pub fn mode_of(meta: &fs::Metadata) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions())
}

pub fn set_mode(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))
}

pub fn set_open_mode(file: &fs::File, mode: u32) -> io::Result<()> {
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(mode))
}

/// Whether a file may be run.
pub fn may_run(meta: &fs::Metadata) -> bool {
    mode_of(meta) & 0o111 != 0
}

/// Remove a link, and not what it points to.
pub fn remove_link(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// Whether a refusal means the modes are in the way, so changing them helps.
pub fn refused_by_mode(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied
}

/// Whether a rename was refused only because a file is open. That refuses nothing here.
pub fn in_use(_: &io::Error) -> bool {
    false
}

/// Never write through a link that sits where the file should be.
pub trait NoFollow {
    fn no_follow(&mut self) -> &mut Self;
}

impl NoFollow for fs::OpenOptions {
    fn no_follow(&mut self) -> &mut Self {
        self.custom_flags(libc::O_NOFOLLOW)
    }
}
