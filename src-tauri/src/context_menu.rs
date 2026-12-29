//! The right-click menu, which is the web engine's own.
//!
//! It has what a text box needs, spelling included where the desktop has a
//! dictionary. It also has a browser's entries: Reload would drop a reply being
//! written, and Back has nowhere to go. Those are taken out, and so is the
//! inspector, which is in the View menu.
pub use platform::trim;

/// Which entries stay, with a separator only between two that do. An entry says
/// whether it is wanted; a separator is None.
fn kept(entries: &[Option<bool>]) -> Vec<bool> {
    let mut keep: Vec<bool> = entries.iter().map(|entry| entry.unwrap_or(false)).collect();
    for i in 0..entries.len() {
        if entries[i].is_none() {
            let after_next = entries[i + 1..].iter().position(Option::is_none).map_or(entries.len(), |n| i + 1 + n);
            keep[i] = keep[..i].contains(&true) && keep[i + 1..after_next].contains(&true);
        }
    }
    keep
}

#[cfg(target_os = "linux")]
mod platform {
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
                let keep = super::kept(&entries);
                for (item, _) in items.iter().zip(&keep).filter(|(_, keep)| !**keep) {
                    menu.remove(item);
                }
                // True shows no menu, which is right when nothing is left in it.
                !keep.contains(&true)
            });
        });
    }
}

#[cfg(windows)]
mod platform {
    use tauri::WebviewWindow;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2Controller, ICoreWebView2_11, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
    };
    use webview2_com::{take_pwstr, ContextMenuRequestedEventHandler};
    use windows::core::{Interface, Result, PWSTR};

    /// WebView2 names its entries in English whatever the language shown.
    fn keeps(name: &str) -> bool {
        matches!(
            name,
            "undo" | "redo" | "cut" | "copy" | "paste" | "pasteAndMatchStyle" | "selectAll" | "emoji" | "spellCheck" | "copyLinkLocation" | "copyImage"
        )
    }

    pub fn trim(window: &WebviewWindow) {
        let _ = window.with_webview(|webview| {
            // SAFETY: called on the thread that made the controller, which is live.
            if let Err(err) = unsafe { watch(&webview.controller()) } {
                eprintln!("could not trim the right-click menu: {err}");
            }
        });
    }

    unsafe fn watch(controller: &ICoreWebView2Controller) -> Result<()> {
        let view: ICoreWebView2_11 = controller.CoreWebView2()?.cast()?;
        let handler = ContextMenuRequestedEventHandler::create(Box::new(|_, args| match args {
            Some(args) => unsafe { trim_items(&args) },
            None => Ok(()),
        }));
        let mut token = 0;
        view.add_ContextMenuRequested(&handler, &mut token)
    }

    unsafe fn trim_items(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> Result<()> {
        let items = args.MenuItems()?;
        let mut count = 0;
        items.Count(&mut count)?;
        let mut entries = Vec::new();
        for i in 0..count {
            let item = items.GetValueAtIndex(i)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
            item.Kind(&mut kind)?;
            let mut name = PWSTR::null();
            item.Name(&mut name)?;
            let name = take_pwstr(name);
            entries.push((kind != COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR).then(|| keeps(&name)));
        }
        let keep = super::kept(&entries);
        for i in (0..count).rev().filter(|i| !keep[*i as usize]) {
            items.RemoveValueAtIndex(i)?;
        }
        // Handled shows no menu, which is right when nothing is left in it.
        if !keep.contains(&true) {
            args.SetHandled(true)?;
        }
        Ok(())
    }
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
