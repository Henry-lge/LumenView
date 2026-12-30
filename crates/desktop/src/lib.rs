//! Shows the interface in a window of its own. The core and the local server
//! run in this process, and only this window gets the link to it.

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use lumenview::{Server, ai, from_env, open_ai};
use lumenview_core::App;
use tauri::webview::{DownloadEvent, NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tokio::net::TcpListener;
use tokio::runtime::Handle;

const WINDOW: &str = "main";
/// What a window shows that the page opens to fill it itself.
const EMPTY: &str = "about:blank";
/// How long the interface has to store its layouts before the program ends.
const LAST_WORDS: Duration = Duration::from_millis(500);

pub struct Run {
    /// Log in with the data from the environment and `.env`.
    pub env: bool,
    /// Lets an AI in, over MCP.
    pub ai: Option<ai::Options>,
    /// Runs next to the real program and to other simulations.
    pub simulation: bool,
}

/// Runs until the window is closed. `core` is only called if the program does
/// not run yet, so that two of them never write the same settings.
pub fn run<F>(runtime: &Handle, options: Run, core: F) -> Result<(), Box<dyn Error>>
where
    F: FnOnce() -> Result<App, Box<dyn Error>> + Send + 'static,
{
    tauri::async_runtime::set(runtime.clone());
    // The core starts tasks from the setup below, which runs on this thread.
    let _guard = runtime.enter();
    let mut context = tauri::generate_context!();
    if options.simulation {
        context.config_mut().identifier.push_str("_simulation");
    }
    let mut builder = tauri::Builder::default();
    // Simulations share nothing, and one on a hidden screen must not swallow
    // the start of another.
    if !options.simulation {
        println!("LumenView is starting. If it is running already, the open window stays.");
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| to_front(app)));
    }
    let app = builder
        .on_window_event(|window, event| {
            // One with charts only just goes, the page notices that.
            if window.label() == WINDOW
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                close(window.app_handle());
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            // Without a terminal nobody would see why there is no window.
            if let Err(e) = open(app.handle(), &options, core) {
                eprintln!("Error: {e}");
                let handle = app.handle().clone();
                let dialog = app.dialog().message(e.to_string()).title("LumenView").kind(MessageDialogKind::Error);
                dialog.show(move |_| handle.exit(1));
            }
            Ok(())
        })
        .build(context)?;
    let code = app.run_return(|app, event| {
        if let RunEvent::Exit = event
            && let Some(core) = app.try_state::<App>()
        {
            core.logout();
        }
    });
    if code == 0 { Ok(()) } else { Err("ended".into()) }
}

fn open<F>(app: &AppHandle, options: &Run, core: F) -> Result<(), Box<dyn Error>>
where
    F: FnOnce() -> Result<App, Box<dyn Error>>,
{
    if !Server::has_page() {
        return Err("The interface is missing in this program, first run \"npm run build\" in the folder web.".into());
    }
    let core = core()?;
    let (hint, login) = if options.env { from_env() } else { Default::default() };
    let listener = tauri::async_runtime::block_on(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))?;
    let addr = listener.local_addr()?;
    let ai = tauri::async_runtime::block_on(open_ai(&core, options.ai.clone()));
    let server = Server::new(core.clone(), addr, hint, ai).with_key_store();
    let router = server.router();
    tauri::async_runtime::spawn(async move { axum::serve(listener, router).await });
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            close(&handle);
        }
    });
    if let Some(login) = login {
        core.login_from_env(login);
    }
    app.manage(core);

    let handle = app.clone();
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(server.start_url().parse()?))
        .title(if options.simulation { "LumenView (Simulation)" } else { "LumenView" })
        .inner_size(1400.0, 900.0)
        .min_inner_size(800.0, 500.0)
        // The port changes with every start, so nothing kept would be found again.
        .incognito(true)
        .on_navigation(move |url| is_own(url, addr) || is_own_file(url, addr))
        .on_download(move |window, event| match event {
            // The name is that of the interface, the folder the one for downloads.
            DownloadEvent::Requested { url, .. } => is_own_file(&url, addr),
            DownloadEvent::Finished { success, .. } => {
                if !success {
                    let german =
                        window.app_handle().state::<App>().settings().appearance.is_some_and(|a| a["language"] == "de");
                    let text = if german {
                        "Die Datei konnte nicht gespeichert werden."
                    } else {
                        "The file could not be saved."
                    };
                    let dialog = window.app_handle().dialog().message(text);
                    dialog.title("LumenView").kind(MessageDialogKind::Error).show(|_| {});
                }
                true
            }
            _ => false,
        })
        .on_new_window(move |url, features| {
            if url.as_str() != EMPTY {
                open_in_browser(&url);
                return NewWindowResponse::Deny;
            }
            match open_charts(&handle, features, addr) {
                Ok(window) => NewWindowResponse::Create { window },
                Err(e) => {
                    eprintln!("Error: {e}");
                    NewWindowResponse::Deny
                }
            }
        })
        .build()?;
    // Charts in windows of their own come back with their layout, without a click.
    #[cfg(target_os = "linux")]
    window.with_webview(|view| {
        use webkit2gtk::{SettingsExt, WebViewExt};
        if let Some(settings) = view.inner().settings() {
            settings.set_javascript_can_open_windows_automatically(true);
        }
    })?;
    #[cfg(not(target_os = "linux"))]
    let _ = window;
    Ok(())
}

/// A window with charts only. The page of the main one fills it, so it must
/// stay empty here.
fn open_charts(app: &AppHandle, features: NewWindowFeatures, addr: SocketAddr) -> tauri::Result<WebviewWindow> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let label = format!("charts-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let (handle, own) = (app.clone(), label.clone());
    WebviewWindowBuilder::new(app, label, WebviewUrl::External(EMPTY.parse().expect("a valid address")))
        .title("LumenView")
        .inner_size(1000.0, 700.0)
        .min_inner_size(400.0, 300.0)
        .window_features(features)
        .incognito(true)
        .on_navigation(move |url| {
            // Closed by the page itself only its content would go.
            if is_own(url, addr)
                && url.path() == "/closed"
                && let Some(window) = handle.get_webview_window(&own)
            {
                let _ = window.destroy();
            }
            url.as_str() == EMPTY
        })
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
}

/// Lets the interface store what still waits, then ends the program.
fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.eval("dispatchEvent(new Event('pagehide'))");
    }
    for window in app.webview_windows().values() {
        let _ = window.hide();
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LAST_WORDS).await;
        app.exit(0);
    });
}

fn to_front(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// The window never leaves the interface.
fn is_own(url: &Url, addr: SocketAddr) -> bool {
    url.scheme() == "http" && url.host_str() == Some(&addr.ip().to_string()) && url.port() == Some(addr.port())
}

/// A file that the interface made itself, as pictures and tables of a chart.
fn is_own_file(url: &Url, addr: SocketAddr) -> bool {
    url.scheme() == "blob" && url.path().parse().is_ok_and(|made_by| is_own(&made_by, addr))
}

/// Only for links to the web, never for files or other programs.
fn open_in_browser(url: &Url) {
    if url.scheme() != "https" {
        return;
    }
    let (program, args): (_, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    let child = Command::new(program).args(args).arg(url.as_str()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_only_what_the_interface_made() {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 4000));
        let own = |url: &str| is_own_file(&url.parse().unwrap(), addr);
        assert!(own("blob:http://127.0.0.1:4000/0b9f"));
        for other in [
            "blob:http://127.0.0.1:4001/0b9f",
            "blob:https://example.com/0b9f",
            "blob:null/0b9f",
            "http://127.0.0.1:4000/",
            "data:text/csv,a",
        ] {
            assert!(!own(other), "{other}");
        }
    }

    #[test]
    fn stays_on_the_interface() {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 4000));
        let own = |url: &str| is_own(&url.parse().unwrap(), addr);
        assert!(own("http://127.0.0.1:4000/"));
        assert!(own("http://127.0.0.1:4000/#start=1"));
        for other in [
            "http://127.0.0.1:4001/",
            "http://localhost:4000/",
            "https://127.0.0.1:4000/",
            "http://127.0.0.1:4000@example.com/",
            "file:///etc/passwd",
            "about:blank",
        ] {
            assert!(!own(other), "{other}");
        }
    }
}
