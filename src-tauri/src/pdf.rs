//! A document as a PDF, made by the web engine the app already runs on.
//!
//! WebKitGTK prints a page to a file through GTK's own "Print to File", with no
//! window and no dialog. That gives real text, the system's fonts, and any
//! script or emoji they cover, with nothing more to ship. The AppImage carries
//! GTK's print backends beside GTK itself.
//!
//! The page is a model's words, so it gets a web view of its own with scripts
//! off, nothing kept, and a policy that loads nothing from anywhere.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use gtk::{glib, prelude::*};
use tauri::AppHandle;
use webkit2gtk::{HardwareAccelerationPolicy, LoadEvent, PrintOperation, PrintOperationExt, SettingsExt, WebContext, WebView, WebViewExt};

/// Long documents take seconds. Past this the engine is stuck.
const TIMEOUT: Duration = Duration::from_secs(60);

const STYLE: &str = "
@page { margin: 18mm 16mm; }
body { font: 11pt/1.5 sans-serif; color: #111; margin: 0; overflow-wrap: anywhere; }
h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 1.2em 0 .4em; break-after: avoid; }
h1 { font-size: 20pt; } h2 { font-size: 15pt; } h3 { font-size: 12.5pt; } h4, h5, h6 { font-size: 11pt; }
body > :first-child { margin-top: 0; }
p, ul, ol, table, pre, blockquote { margin: 0 0 .8em; }
a { color: #1a4f9c; }
table { border-collapse: collapse; width: 100%; font-size: 10pt; }
th, td { border: 1px solid #bbb; padding: 4pt 6pt; text-align: left; vertical-align: top; }
th { background: #f0f0f0; } tr { break-inside: avoid; }
code { font-family: monospace; font-size: .92em; }
pre { background: #f6f6f6; border: 1px solid #ddd; padding: 6pt 8pt; white-space: pre-wrap; font-size: 9.5pt; line-height: 1.4; }
blockquote { border-left: 3px solid #ccc; padding-left: 10pt; color: #444; }
hr { border: 0; border-top: 1px solid #ccc; margin: 1em 0; }
img { max-width: 100%; }
.code-head { display: none; }
";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The whole page to print, around the sanitised HTML the window made.
fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:\">\
         <title>{}</title><style>{STYLE}</style></head><body>{body}</body></html>",
        escape(title)
    )
}

/// Everything one print needs to stay alive until it ends.
type Job = Rc<RefCell<Option<(gtk::OffscreenWindow, WebView, Option<PrintOperation>)>>>;

/// Write `body` to `path` as a PDF. Call it off the main thread, which does the work.
pub fn write(app: &AppHandle, title: &str, body: &str, path: &Path) -> Result<(), String> {
    let (tell, told) = channel::<Result<(), String>>();
    let html = page(title, body);
    let uri = url::Url::from_file_path(path).map_err(|()| "That is not a full path.".to_string())?.to_string();
    app.run_on_main_thread(move || start(&html, uri, tell)).map_err(|e| e.to_string())?;
    told.recv_timeout(TIMEOUT).unwrap_or_else(|_| Err("Making the PDF took too long.".into()))?;
    let made = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if made == 0 {
        return Err("The PDF came out empty.".into());
    }
    Ok(())
}

fn start(html: &str, uri: String, tell: Sender<Result<(), String>>) {
    let view = WebView::with_context(&WebContext::new_ephemeral());
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_enable_javascript(false);
        // A window off the screen has no graphics to speed up. On Wayland WebKit
        // asks for them all the same, and ends the whole app when it gets none.
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
    let window = gtk::OffscreenWindow::new();
    window.add(&view);
    window.show_all();
    let job: Job = Rc::new(RefCell::new(None));

    let ended = {
        let job = job.clone();
        move |result: Result<(), String>| {
            // The first answer counts; the timeout may already have given up.
            let _ = tell.send(result);
            // Not from inside a signal of the thing being dropped.
            let job = job.clone();
            glib::idle_add_local_once(move || {
                if let Some((window, ..)) = job.borrow_mut().take() {
                    window.close();
                }
            });
        }
    };

    let loaded = {
        let (job, ended) = (job.clone(), ended.clone());
        move |view: &WebView, event: LoadEvent| {
            if event != LoadEvent::Finished {
                return;
            }
            let settings = gtk::PrintSettings::new();
            // GTK finds the printer by the name it shows, which is translated.
            settings.set_printer(&glib::dgettext(Some("gtk30"), "Print to File"));
            settings.set("output-uri", Some(&uri));
            settings.set("output-file-format", Some("pdf"));
            let print = PrintOperation::new(view);
            print.set_print_settings(&settings);
            // The paper people use where they live: A4, or Letter.
            print.set_page_setup(&gtk::PageSetup::new());
            let failed = ended.clone();
            print.connect_failed(move |_, error| failed(Err(error.to_string())));
            let finished = ended.clone();
            print.connect_finished(move |_| finished(Ok(())));
            print.print();
            if let Some(job) = job.borrow_mut().as_mut() {
                job.2 = Some(print);
            }
        }
    };
    view.connect_load_changed(loaded);
    view.connect_web_process_terminated(move |_, _| ended(Err("The web engine stopped.".into())));
    *job.borrow_mut() = Some((window, view.clone(), None));
    view.load_html(html, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_loads_nothing_and_its_title_is_text() {
        let page = page("a</title><script>", "<p>hi</p>");
        assert!(page.contains("default-src 'none'") && page.contains("<title>a&lt;/title&gt;&lt;script&gt;</title>"), "{page}");
        assert!(page.contains("<body><p>hi</p></body>"));
    }
}
