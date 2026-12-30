//! What differs between Linux distributions: the names of packages, the command
//! that installs them, and Ubuntu's rule against sandboxes. Everything else in
//! this folder is the same on all of them.

use std::fs;

/// The packages with a Vulkan driver, for the message that there is none.
pub const VULKAN_PACKAGES: &str = "Fedora: vulkan-loader and mesa-vulkan-drivers. Debian or Ubuntu: libvulkan1 and mesa-vulkan-drivers";

/// A distribution, by the names in `/etc/os-release`: its own, then those it is based on.
pub struct Distro(Vec<String>);

impl Distro {
    pub fn parse(os_release: &str) -> Self {
        let ids = os_release.lines().filter_map(|line| line.strip_prefix("ID=").or_else(|| line.strip_prefix("ID_LIKE=")));
        Self(ids.flat_map(|ids| ids.trim_matches('"').split_whitespace()).map(str::to_string).collect())
    }

    fn is(&self, id: &str) -> bool {
        self.0.iter().any(|own| own.starts_with(id))
    }

    /// The command that installs OpenSSL 3.
    pub fn install_openssl_3(&self) -> Option<&'static str> {
        if self.is("arch") {
            Some("sudo pacman -S openssl-3")
        } else if self.is("fedora") {
            Some("sudo dnf install openssl3-libs")
        } else if self.is("debian") || self.is("ubuntu") {
            Some("sudo apt install libssl3")
        } else if self.is("suse") || self.is("opensuse") {
            Some("sudo zypper install libopenssl3")
        } else {
            None
        }
    }
}

/// Whether AppArmor refuses user namespaces to programs it does not know, as
/// on Ubuntu 23.10 and later. bubblewrap needs them.
pub fn apparmor_restricts_userns() -> bool {
    fs::read_to_string("/proc/sys/kernel/apparmor_restrict_unprivileged_userns").is_ok_and(|text| text.trim() == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each one's `/etc/os-release`, as far as it matters here.
    fn installs(os_release: &str) -> Option<&'static str> {
        Distro::parse(os_release).install_openssl_3()
    }

    #[test]
    fn debian() {
        assert_eq!(installs("PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nID=debian\n"), Some("sudo apt install libssl3"));
    }

    #[test]
    fn ubuntu_and_what_is_based_on_it() {
        assert_eq!(installs("NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n"), Some("sudo apt install libssl3"));
        assert_eq!(installs("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n"), Some("sudo apt install libssl3"));
    }

    #[test]
    fn fedora() {
        assert_eq!(installs("ID=fedora\nVERSION_ID=45\n"), Some("sudo dnf install openssl3-libs"));
    }

    #[test]
    fn arch_and_what_is_based_on_it() {
        assert_eq!(installs("NAME=\"Arch Linux\"\nID=arch\n"), Some("sudo pacman -S openssl-3"));
        assert_eq!(installs("ID=manjaro\nID_LIKE=arch\n"), Some("sudo pacman -S openssl-3"));
    }

    #[test]
    fn opensuse() {
        assert_eq!(installs("ID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"\n"), Some("sudo zypper install libopenssl3"));
        assert_eq!(installs("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n"), Some("sudo zypper install libopenssl3"));
    }

    #[test]
    fn one_that_is_not_known_gets_no_command() {
        assert_eq!(installs("ID=nixos\n"), None);
        assert_eq!(installs(""), None);
    }
}
