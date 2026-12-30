//! Data under the app's old name. It never had that name on Windows. There,
//! looking would be beside the data folder, in the person's home, and could
//! take a project for it.

use std::path::{Path, PathBuf};

pub fn migrate_legacy_user_data(_: &Path) -> Option<PathBuf> {
    None
}

pub fn do_not_carry_across(_: &Path) {}
