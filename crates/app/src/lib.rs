//! Serves the user interface and the core to a browser on this computer, and
//! only to the one the program opened. `docs/interface.md` describes it.

pub mod ai;
pub mod calendar;
mod feeds;
pub mod figures;
mod import;
mod journal;
pub mod market;
pub mod notify;
mod refill;
pub mod rules;
mod server;
mod voice;

use std::io;
use std::net::Ipv4Addr;
use std::process::{Command, Stdio};
use std::time::Duration;

use lumenview_api::Unfinished;
use lumenview_core::{App, EnvLogin};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

pub use server::{EnvHint, Server};

pub struct Run {
    /// 0 picks a free one.
    pub port: u16,
    pub browser: bool,
    /// Log in with the data from the environment and `.env`.
    pub env: bool,
    /// Lets an AI in, over MCP.
    pub ai: Option<ai::Options>,
    /// Another address for Telegram, for tests.
    pub telegram: Option<String>,
    /// Another address for the economic calendar, for tests.
    pub calendar: Option<String>,
    /// Another address for the marketplace, for tests.
    pub market: Option<String>,
    /// A port of this computer instead of Capital.com, for tests.
    pub capital: Option<u16>,
}

/// Runs until Ctrl+C.
pub async fn run(app: App, options: Run) -> io::Result<()> {
    if !Server::has_page() {
        let help = "the interface is missing in this program, first run \"npm run build\" in the folder web";
        return Err(io::Error::other(help));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, options.port)).await?;
    let (hint, login) = if options.env { from_env() } else { Default::default() };
    let ai = open_ai(&app, options.ai).await;
    let server = Server::new(app.clone(), listener.local_addr()?, hint, ai);
    let server = match options.telegram {
        Some(address) => server.telegram_at(address),
        None => server,
    };
    let server = match options.calendar {
        Some(address) => server.calendar_at(address),
        None => server,
    };
    let server = match options.market {
        Some(address) => server.market_at(address),
        None => server,
    };
    let server = match options.capital {
        Some(port) => server.capital_at(port),
        None => server.with_key_store(),
    };
    let url = server.start_url();
    println!("LumenView is running. This link works once:\n  {url}\nStop with Ctrl+C");
    if let Some(login) = login {
        println!("Logging in with .env or environment variables, --no-env turns that off");
        app.login_from_env(login);
    }
    if options.browser && open_browser(&url).is_err() {
        println!("The browser could not be opened, please open the link yourself.");
    }
    let served = tokio::select! {
        r = axum::serve(listener, server.router()) => r,
        r = tokio::signal::ctrl_c() => r,
    };
    app.logout();
    served
}

/// How long other work that blocks a thread may go on at the end of the program.
const LAST_WORK: Duration = Duration::from_secs(1);

/// Ends the runtime at the end of the program. Dropping it would wait for all
/// that blocks a thread, and the lookup of a name can do that for long. What is
/// being written or sent ([`Unfinished`]) still comes to its end, and what was
/// recorded gets to the disk.
pub fn end(runtime: Runtime, app: Option<&App>) {
    runtime.shutdown_timeout(LAST_WORK);
    Unfinished::wait();
    if let Some(app) = app {
        app.write_records();
    }
}

/// Opens the access for an AI. The program also runs without it.
pub async fn open_ai(app: &App, options: Option<ai::Options>) -> Option<ai::Ai> {
    let options = options?;
    let port = options.port;
    match ai::Ai::start(app, options).await {
        Ok(ai) => Some(ai),
        Err(e) => {
            println!("No access for an AI (port {port}): {e}");
            None
        }
    }
}

/// What the interface may know, and the login if the data is complete.
pub fn from_env() -> (EnvHint, Option<EnvLogin>) {
    match EnvLogin::load() {
        Ok(env) => {
            if env.open_permissions {
                println!("Note: other users can read .env. To change that: chmod 600 .env");
            }
            let hint = EnvHint { server: env.server.clone(), open_permissions: env.open_permissions, problem: false };
            (hint, Some(env).filter(EnvLogin::is_complete))
        }
        Err(e) => {
            println!("No automatic login: {e}");
            (EnvHint { problem: true, ..EnvHint::default() }, None)
        }
    }
}

pub(crate) fn open_browser(url: &str) -> io::Result<()> {
    let (program, args): (_, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    let mut child = Command::new(program).args(args).arg(url).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
