//! The right-click menu, which is WebKitGTK's own.
//!
//! It has what a text box needs, spelling included where the desktop has a
//! dictionary. It also has a browser's entries: Reload would drop a reply being
//! written, and Back has nowhere to go. Those are taken out, and so is the
//! inspector, which is in the View menu.
use tauri::WebviewWindow;
use webkit2gtk::{ContextMenuAction as Action, ContextMenuExt, ContextMenuItemExt, WebViewExt};

fn keeps(action: Action) -> bool {
    matches!(
        action,
        Action::Copy
            | Action::Cut
            | Action::Paste
            | Action::PasteAsPlainText
            | Action::Delete
            | Action::SelectAll
            | Action::InputMethods
            | Action::InsertEmoji
            | Action::SpellingGuess
            | Action::NoGuessesFound
            | Action::IgnoreSpelling
            | Action::LearnSpelling
            | Action::IgnoreGrammar
            | Action::CopyLinkToClipboard
            | Action::CopyImageToClipboard
    )
}

/// Which entries stay, with a separator only between two that do.
fn kept(entries: &[Option<Action>]) -> Vec<bool> {
    let mut keep: Vec<bool> = entries.iter().map(|entry| entry.is_some_and(keeps)).collect();
    for i in 0..entries.len() {
        if entries[i].is_none() {
            let after_next = entries[i + 1..].iter().position(Option::is_none).map_or(entries.len(), |n| i + 1 + n);
            keep[i] = keep[..i].contains(&true) && keep[i + 1..after_next].contains(&true);
        }
    }
    keep
}

pub fn trim(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        webview.inner().connect_context_menu(|_, menu, _, _| {
            let items = menu.items();
            let entries: Vec<_> = items.iter().map(|item| (!item.is_separator()).then(|| item.stock_action())).collect();
            let keep = kept(&entries);
            for (item, _) in items.iter().zip(&keep).filter(|(_, keep)| !**keep) {
                menu.remove(item);
            }
            // True shows no menu, which is right when nothing is left in it.
            !keep.contains(&true)
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_editing_entries_stay_and_separators_stay_between_them() {
        let page = [Some(Action::GoBack), Some(Action::GoForward), Some(Action::Stop), Some(Action::Reload)];
        assert_eq!(kept(&page), [false; 4]);
        let text = [Some(Action::OpenLink), None, Some(Action::Copy), None, Some(Action::Reload), None, Some(Action::SelectAll), None];
        assert_eq!(kept(&text), [false, false, true, false, false, true, true, false]);
    }
}
