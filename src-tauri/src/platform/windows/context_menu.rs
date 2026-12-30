//! The right-click menu of WebView2.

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
    let keep = crate::context_menu::kept(&entries);
    for i in (0..count).rev().filter(|i| !keep[*i as usize]) {
        items.RemoveValueAtIndex(i)?;
    }
    // Handled shows no menu, which is right when nothing is left in it.
    if !keep.contains(&true) {
        args.SetHandled(true)?;
    }
    Ok(())
}
