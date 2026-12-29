//! File modes, no-follow opens and symlinks, on systems that have them and on
//! Windows, which has no mode bits.
//!
//! On Windows the app's data is kept from other accounts by the permissions a
//! user profile already passes on to what is made inside it. So a mode is
//! accepted and ignored there, and reads back as the owner's alone.

use std::fs;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub use std::os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt};
#[cfg(windows)]
pub use windows_side::{symlink, DirBuilderExt, OpenOptionsExt};

/// The mode bits of `meta`, with the file-type bits on Unix.
#[cfg(unix)]
pub fn mode_of(meta: &fs::Metadata) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions())
}

#[cfg(windows)]
pub fn mode_of(meta: &fs::Metadata) -> u32 {
    if meta.is_dir() {
        0o700
    } else {
        0o600
    }
}

#[cfg(unix)]
pub fn set_mode(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))
}

/// Still an error when there is nothing at `path`, as on Unix.
#[cfg(windows)]
pub fn set_mode(path: impl AsRef<Path>, _: u32) -> io::Result<()> {
    fs::metadata(path).map(|_| ())
}

#[cfg(unix)]
pub fn set_open_mode(file: &fs::File, mode: u32) -> io::Result<()> {
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(mode))
}

#[cfg(windows)]
pub fn set_open_mode(_: &fs::File, _: u32) -> io::Result<()> {
    Ok(())
}

/// Never write through a link that sits where the file should be.
pub trait NoFollow {
    fn no_follow(&mut self) -> &mut Self;
}

impl NoFollow for fs::OpenOptions {
    #[cfg(unix)]
    fn no_follow(&mut self) -> &mut Self {
        self.custom_flags(libc::O_NOFOLLOW)
    }

    /// The link itself is opened, not what it points to.
    #[cfg(windows)]
    fn no_follow(&mut self) -> &mut Self {
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        std::os::windows::fs::OpenOptionsExt::custom_flags(self, FILE_FLAG_OPEN_REPARSE_POINT.0)
    }
}

#[cfg(windows)]
mod windows_side {
    use super::*;
    use std::os::windows::fs::{symlink_dir, symlink_file};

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
}
