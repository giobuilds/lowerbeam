//! The right-click menu of WebKitGTK.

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

pub fn trim(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        webview.inner().connect_context_menu(|_, menu, _, _| {
            let items = menu.items();
            let entries: Vec<_> = items.iter().map(|item| (!item.is_separator()).then(|| keeps(item.stock_action()))).collect();
            let keep = crate::context_menu::kept(&entries);
            for (item, _) in items.iter().zip(&keep).filter(|(_, keep)| !**keep) {
                menu.remove(item);
            }
            // True shows no menu, which is right when nothing is left in it.
            !keep.contains(&true)
        });
    });
}
