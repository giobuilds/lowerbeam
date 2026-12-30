//! The right-click menu, which is the web engine's own.
//!
//! It has what a text box needs, spelling included where the desktop has a
//! dictionary. It also has a browser's entries: Reload would drop a reply being
//! written, and Back has nowhere to go. Those are taken out, and so is the
//! inspector, which is in the View menu.
pub use crate::platform::context_menu::trim;

/// Which entries stay, with a separator only between two that do. An entry says
/// whether it is wanted; a separator is None.
pub fn kept(entries: &[Option<bool>]) -> Vec<bool> {
    let mut keep: Vec<bool> = entries.iter().map(|entry| entry.unwrap_or(false)).collect();
    for i in 0..entries.len() {
        if entries[i].is_none() {
            let after_next = entries[i + 1..].iter().position(Option::is_none).map_or(entries.len(), |n| i + 1 + n);
            keep[i] = keep[..i].contains(&true) && keep[i + 1..after_next].contains(&true);
        }
    }
    keep
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_editing_entries_stay_and_separators_stay_between_them() {
        let page = [Some(false); 4];
        assert_eq!(kept(&page), [false; 4]);
        // Open link | Copy | Reload | Select all |
        let text = [Some(false), None, Some(true), None, Some(false), None, Some(true), None];
        assert_eq!(kept(&text), [false, false, true, false, false, true, true, false]);
    }
}
