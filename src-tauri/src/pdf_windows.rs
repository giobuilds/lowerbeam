//! A document as a PDF, made by the web engine the app already runs on.
//!
//! WebView2 prints a page to a file with no window and no dialog. That gives
//! real text, the system's fonts, and any script or emoji they cover, with
//! nothing more to ship.
//!
//! The page is a model's words, so it gets a web view of its own with scripts
//! off, nothing kept, and every request refused but the one for the page.
use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2Environment6,
    ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2_7, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
};
use webview2_com::{
    take_pwstr, CreateCoreWebView2ControllerCompletedHandler, NavigationCompletedEventHandler, PrintToPdfCompletedHandler, ProcessFailedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{w, Interface, Result as Win, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::HWND_MESSAGE;

use crate::pdf_page::page;

/// Long documents take seconds. Past this the engine is stuck.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Where the page says it is. Such a name leads nowhere, and is never looked up.
const ADDRESS: PCWSTR = w!("https://document.invalid/");

thread_local! {
    /// The web views at work, on the main thread, which made them.
    static VIEWS: RefCell<Vec<(u64, ICoreWebView2Controller)>> = const { RefCell::new(Vec::new()) };
}

type Tell = Sender<Result<(), String>>;

/// Write `body` to `path` as a PDF. Call it off the main thread, which does the work.
pub fn write(app: &AppHandle, title: &str, body: &str, path: &Path) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tell, told) = channel();
    let html = page(title, body);
    let target = HSTRING::from(path.as_os_str());
    let over = Arc::new(AtomicBool::new(false));
    let window = app.get_webview_window("main").ok_or("The window is closed.")?;
    let given_up = over.clone();
    window
        .with_webview(move |webview| {
            // SAFETY: on the thread the window's own web view was made on.
            if let Err(err) = unsafe { start(id, &webview.environment(), html, target, tell.clone(), given_up) } {
                let _ = tell.send(Err(err.message()));
            }
        })
        .map_err(|e| e.to_string())?;
    let result = told.recv_timeout(TIMEOUT).unwrap_or_else(|_| Err("Making the PDF took too long.".into()));
    over.store(true, Ordering::SeqCst);
    let _ = app.run_on_main_thread(move || {
        let done: Vec<_> = VIEWS.with_borrow_mut(|views| views.extract_if(.., |(view, _)| *view == id).collect());
        for (_, controller) in done {
            // SAFETY: on the thread that made it, and outside its own callbacks.
            let _ = unsafe { controller.Close() };
        }
    });
    result?;
    let made = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if made == 0 {
        return Err("The PDF came out empty.".into());
    }
    Ok(())
}

unsafe fn start(id: u64, environment: &ICoreWebView2Environment, html: String, target: HSTRING, tell: Tell, given_up: Arc<AtomicBool>) -> Win<()> {
    let maker: ICoreWebView2Environment10 = environment.cast()?;
    let options = maker.CreateCoreWebView2ControllerOptions()?;
    options.SetIsInPrivateModeEnabled(true)?;
    let environment = environment.clone();
    let made = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |error, controller| {
        let ready = || {
            error?;
            let controller = controller.ok_or(E_POINTER)?;
            if given_up.load(Ordering::SeqCst) {
                return unsafe { controller.Close() };
            }
            VIEWS.with_borrow_mut(|views| views.push((id, controller.clone())));
            unsafe { load(&controller, environment, html, target, tell.clone()) }
        };
        if let Err(err) = ready() {
            let _ = tell.send(Err(err.message()));
        }
        Ok(())
    }));
    // A parent for windows that are never shown.
    maker.CreateCoreWebView2ControllerWithOptions(HWND_MESSAGE, &options, &made)
}

/// Put the page in the web view, and print it once it is there.
unsafe fn load(controller: &ICoreWebView2Controller, environment: ICoreWebView2Environment, html: String, target: HSTRING, tell: Tell) -> Win<()> {
    let view = controller.CoreWebView2()?;
    view.Settings()?.SetIsScriptEnabled(false)?;
    let mut token = 0;

    // Handed over here because a page given as text may only be 2 MB.
    view.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
    let maker = environment.clone();
    let asked = WebResourceRequestedEventHandler::create(Box::new(move |_, args| match args {
        Some(args) => unsafe { answer(&maker, &args, &html) },
        None => Ok(()),
    }));
    view.add_WebResourceRequested(&asked, &mut token)?;

    let ended = tell.clone();
    let failed = ProcessFailedEventHandler::create(Box::new(move |_, _| {
        let _ = ended.send(Err("The web engine stopped.".into()));
        Ok(())
    }));
    view.add_ProcessFailed(&failed, &mut token)?;

    let loaded = NavigationCompletedEventHandler::create(Box::new(move |view, args| {
        let print = || {
            let mut fine = BOOL(0);
            unsafe { args.ok_or(E_POINTER)?.IsSuccess(&mut fine)? };
            if !fine.as_bool() {
                let _ = tell.send(Err("The page did not load.".into()));
                return Ok(());
            }
            unsafe { print(&view.ok_or(E_POINTER)?, &environment, &target, tell.clone()) }
        };
        if let Err(err) = print() {
            let err: windows::core::Error = err;
            let _ = tell.send(Err(err.message()));
        }
        Ok(())
    }));
    view.add_NavigationCompleted(&loaded, &mut token)?;
    view.Navigate(ADDRESS)
}

/// The page itself, and a refusal for whatever it asks for.
unsafe fn answer(maker: &ICoreWebView2Environment, args: &ICoreWebView2WebResourceRequestedEventArgs, html: &str) -> Win<()> {
    let mut uri = PWSTR::null();
    args.Request()?.Uri(&mut uri)?;
    let response = if take_pwstr(uri) == ADDRESS.to_string().unwrap_or_default() {
        let body = SHCreateMemStream(Some(html.as_bytes()));
        maker.CreateWebResourceResponse(body.as_ref(), 200, w!("OK"), w!("Content-Type: text/html; charset=utf-8"))?
    } else {
        maker.CreateWebResourceResponse(None, 403, w!("Forbidden"), w!(""))?
    };
    args.SetResponse(&response)
}

unsafe fn print(view: &ICoreWebView2, environment: &ICoreWebView2Environment, target: &HSTRING, tell: Tell) -> Win<()> {
    let settings = environment.cast::<ICoreWebView2Environment6>()?.CreatePrintSettings()?;
    let (width, height) = paper();
    settings.SetPageWidth(width)?;
    settings.SetPageHeight(height)?;
    // The margins of the page's own style, which these would replace.
    let (tall, wide) = (18.0 / 25.4, 16.0 / 25.4);
    settings.SetMarginTop(tall)?;
    settings.SetMarginBottom(tall)?;
    settings.SetMarginLeft(wide)?;
    settings.SetMarginRight(wide)?;
    settings.SetShouldPrintBackgrounds(true)?;
    settings.SetShouldPrintHeaderAndFooter(false)?;
    let printed = PrintToPdfCompletedHandler::create(Box::new(move |error, fine| {
        let _ = tell.send(match error {
            Ok(()) if fine => Ok(()),
            Ok(()) => Err("The web engine could not write it.".into()),
            Err(err) => Err(err.message()),
        });
        Ok(())
    }));
    view.cast::<ICoreWebView2_7>()?.PrintToPdf(target, &settings, &printed)
}

/// The paper people use where they live, in inches: Letter, or A4.
fn paper() -> (f64, f64) {
    let mut number = [0u16; 2];
    // SAFETY: the number is written over both halves of `number`, whose size goes along.
    let got = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER, Some(&mut number)) };
    // 1 is Letter and 5 is Legal, for the places that use those.
    if got != 0 && matches!(number[0], 1 | 5) {
        (8.5, 11.0)
    } else {
        (210.0 / 25.4, 297.0 / 25.4)
    }
}
