//! Checks whether MT5 brokers can be reached and used through the web terminal
//! protocol. Everything but `demo-order`, `trade-check` and `demo-test` only
//! reads.

mod appcheck;
mod follow;
mod livecheck;
mod login;
mod measure;
mod newlist;
mod reach;
mod ready;
mod tradecheck;

use std::error::Error;
use std::process::ExitCode;
use std::time::Duration;

use lexopt::prelude::*;
use lumenview_core::EnvLogin;
use time::OffsetDateTime;
use time::macros::format_description;

type Result<T = ()> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const HELP: &str = "\
mt5probe: test the connection to MT5 without an installed MT5

  mt5probe search <broker>      find the names of the servers of a broker
  mt5probe reach <server> ...   check connection and certificate, without an account
  mt5probe login                log in and read data, without an order
  mt5probe livecheck            measure clock, candles, records and reconnecting, without an order
  mt5probe appcheck             check the core of lumenview without a window, without an order
  mt5probe ready                check whether the app would send orders on the account, without an order
  mt5probe follow               write down what the server says about changes of the account, without an order
  mt5probe measure [<symbol> ...]
                                measure unused fields and market depth, demo account only, at most two
                                symbols, without an order
  mt5probe demo-order --confirm-demo-order
                                open and close the smallest order on a demo account
  mt5probe trade-check --confirm-demo-order
                                check all kinds of orders on a demo account, at most 40 with 0.01 lots
                                each (one with 0.02), then close everything of its own again
  mt5probe demo-test --confirm-demo-order
                                the same, and before it account, symbols, candles, prices and market depth,
                                after it the history. Ends with a list of what is ok, for one demo account
                                and one login. The log is demo-test.txt

Options:
  --server <name>               as the broker names it, otherwise MT5_SERVER
  --symbol <name>               exactly as at the broker, with its ending, otherwise EURUSD
  --cert-sha256 <fingerprint>   accept this certificate, see \"reach\"
  --allow-unverified-cert       accept any certificate (demo account only: an attacker in the
                                network could read the password)
  --host <address>              login: use this access server. trade-check, demo-test: a simulator that
                                runs on this computer, 127.0.0.1:<port>
  --max <n>                     reach: at most so many access servers of each server, otherwise 3
  --candle                      livecheck: also compare a candle for two minutes
  --records                     livecheck: only clock and records
  --minutes <n>                 follow: how long, otherwise 10. With 0 it reads only once. measure: 2 to 15
  --change-list <symbol>        measure: after a third of the time, add this symbol to the market depth
                                and take it out again, over and over
  --raw <file>                  follow, measure: also write the raw data to this new file,
                                trade-check: the log, otherwise broker-test.txt

Account number and password are asked for or read from MT5_LOGIN and MT5_PASSWORD, also from the
file .env in the current folder. They cannot be given as arguments. The connection parameters come from
connection.conf, in the current folder or in the one for settings.
";

pub struct Flags {
    names: Vec<String>,
    server: Option<String>,
    symbol: String,
    pin: Option<String>,
    any_certificate: bool,
    host: Option<String>,
    max: usize,
    candle: bool,
    records: bool,
    confirmed: bool,
    minutes: u64,
    change_list: Option<String>,
    raw: Option<std::path::PathBuf>,
}

fn parse(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<(String, Flags)> {
    let mut f = Flags {
        names: vec![],
        server: None,
        symbol: "EURUSD".into(),
        pin: None,
        any_certificate: false,
        host: None,
        max: 3,
        candle: false,
        records: false,
        confirmed: false,
        minutes: 10,
        change_list: None,
        raw: None,
    };
    let mut args = lexopt::Parser::from_args(args);
    while let Some(arg) = args.next()? {
        match arg {
            Value(v) => f.names.push(v.string()?),
            Long("server") => f.server = Some(args.value()?.string()?),
            Long("symbol") => f.symbol = args.value()?.string()?,
            Long("cert-sha256") => f.pin = Some(args.value()?.string()?.to_lowercase()),
            Long("allow-unverified-cert") => f.any_certificate = true,
            Long("host") => f.host = Some(args.value()?.string()?),
            Long("max") => f.max = args.value()?.parse()?,
            Long("candle") => f.candle = true,
            Long("records") => f.records = true,
            Long("minutes") => f.minutes = args.value()?.parse()?,
            Long("change-list") => f.change_list = Some(args.value()?.string()?),
            Long("raw") => f.raw = Some(args.value()?.into()),
            Long("confirm-demo-order") => f.confirmed = true,
            Long("help") | Short('h') => return Ok(("help".into(), f)),
            _ => return Err(arg.unexpected().into()),
        }
    }
    if f.names.is_empty() {
        return Err("no command, \"mt5probe help\" shows all".into());
    }
    Ok((f.names.remove(0), f))
}

async fn run(command: &str, mut flags: Flags, env: EnvLogin) -> Result {
    flags.server = flags.server.or_else(|| env.server.clone());
    match command {
        "help" => print!("{HELP}"),
        "search" => reach::search(&flags).await?,
        "reach" => reach::reach(&flags).await?,
        "login" => login::login(&flags, env).await?,
        "livecheck" => livecheck::run(&flags, env).await?,
        "appcheck" => appcheck::run(&flags, env).await?,
        "ready" => ready::run(&flags, env).await?,
        "follow" => follow::run(&flags, env).await?,
        "measure" => measure::run(&flags, env).await?,
        "demo-order" => login::demo_order(&flags, env).await?,
        "trade-check" => tradecheck::run(&flags, env, false).await?,
        "demo-test" => tradecheck::run(&flags, env, true).await?,
        other => return Err(format!("unknown command {other:?}").into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let runtime = runtime.expect("the system gives threads");
    let code = runtime.block_on(work());
    // Nothing is left to do, only a request to the web may still wait.
    runtime.shutdown_timeout(Duration::from_secs(1));
    code
}

async fn work() -> ExitCode {
    let work = async {
        let (command, flags) = parse(std::env::args_os().skip(1))?;
        let env = EnvLogin::load()?;
        if env.open_permissions {
            println!("Note: other users can read .env. To change that: chmod 600 .env");
        }
        // An order runs to its end, Ctrl+C or not.
        if matches!(command.as_str(), "demo-order" | "trade-check" | "demo-test") {
            return run(&command, flags, env).await;
        }
        tokio::select! {
            r = run(&command, flags, env) => r,
            _ = tokio::signal::ctrl_c() => Err("stopped".into()),
        }
    };
    match work.await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A second of the server's clock as text.
fn clock(at: i64) -> String {
    let format = format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    OffsetDateTime::from_unix_timestamp(at).ok().and_then(|t| t.format(format).ok()).unwrap_or_else(|| "-".into())
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

/// Logs in to the simulator.
#[cfg(test)]
async fn simulated(sim: &mt5_sim::Server) -> lv_mt5::Terminal {
    use std::sync::Arc;
    let place = lv_mt5::Place::Fixed(lv_mt5::transport::Address::parse(&sim.addr()).unwrap());
    let password = String::from("simulation").into();
    let access = lv_mt5::Access::new("Sim-Demo", 1000, password, place, mt5_sim::CONNECTION_KEY, Arc::new(|_| true));
    lv_mt5::Terminal::open(access, Arc::new(|_| {})).await.unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(args: &[&str]) -> Result<(String, Flags)> {
        parse(args.iter().map(Into::into))
    }

    #[test]
    fn arguments() {
        let (command, f) = flags(&["reach", "A-Demo", "--max", "1", "B-Demo"]).unwrap();
        assert_eq!((command.as_str(), f.names, f.max), ("reach", vec!["A-Demo".into(), "B-Demo".into()], 1));
        assert!(flags(&[]).is_err() && flags(&["login", "--password", "x"]).is_err());
        assert_eq!(clock(1_798_498_800), "2026-12-28 23:00:00");
    }

    #[tokio::test]
    async fn demo_orders_need_a_confirmation() {
        let (command, f) = flags(&["demo-order", "--server", "X-Demo"]).unwrap();
        let e = run(&command, f, EnvLogin::default()).await.unwrap_err().to_string();
        assert!(e.contains("--confirm-demo-order"), "{e}");
    }
}
