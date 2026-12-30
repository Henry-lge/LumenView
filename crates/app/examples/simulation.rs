//! For development only: the interface with invented prices.
//!
//! `cargo run -p lumenview --example simulation -- [--port n] [--browser] [--env] [--ai-port n]
//! [--broker] [--dir folder]`
//!
//! `--broker` behaves like the measured broker, with few prices and slow
//! answers. `--at host:port` uses a simulator that already runs. `--telegram url`
//! sends alarms there instead of to Telegram, `--calendar url` reads the
//! economic calendar from there, `--capital port` asks that port of this
//! computer instead of Capital.com. `--market url` reads the marketplace from
//! there. `--dir folder` keeps what the program saves, for example plugins.
//! Without it nothing is saved.

use lexopt::prelude::*;
use lumenview::{Run, ai, run};
use lumenview_core::{App, Options, Simulator};
use mt5_sim::{CONTROLS, Config, Server};

const SERVER: &str = "Simulation-Demo";
const LOGIN: u64 = 1000;
const PASSWORD: &str = "simulation";

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Run {
        port: 0,
        browser: false,
        env: false,
        ai: Some(Default::default()),
        telegram: None,
        calendar: None,
        capital: None,
        market: None,
    };
    let (mut at, mut like_broker, mut config_dir) = (None, false, None);
    let mut args = lexopt::Parser::from_env();
    while let Some(arg) = args.next()? {
        match arg {
            Long("port") => options.port = args.value()?.parse()?,
            Long("browser") => options.browser = true,
            Long("env") => options.env = true,
            Long("ai-port") => options.ai = Some(ai::Options { port: args.value()?.parse()?, dir: None }),
            Long("telegram") => options.telegram = Some(args.value()?.string()?),
            Long("calendar") => options.calendar = Some(args.value()?.string()?),
            Long("market") => options.market = Some(args.value()?.string()?),
            Long("capital") => options.capital = Some(args.value()?.parse()?),
            Long("broker") => like_broker = true,
            Long("dir") => config_dir = Some(args.value()?.into()),
            Long("at") => at = Some(args.value()?.string()?),
            _ => return Err(arg.unexpected().into()),
        }
    }
    let address = match at {
        Some(address) => address,
        None => {
            let sim = Server::start(if like_broker {
                Config::like_broker(LOGIN, PASSWORD)
            } else {
                Config::demo(LOGIN, PASSWORD)
            })
            .await?;
            let address = sim.addr();
            println!("Commands: {CONTROLS}");
            std::thread::spawn(move || {
                for line in std::io::stdin().lines().map_while(Result::ok) {
                    sim.control(&line);
                }
                // Keep the simulator without a terminal, too.
                std::mem::forget(sim);
            });
            address
        }
    };
    println!("SIMULATION with invented prices. Server {SERVER}, account {LOGIN}, password {PASSWORD}");
    let simulator = Some(Simulator { server: SERVER.into(), address });
    Ok(run(App::new(Options { simulator, config_dir, ..Options::default() })?, options).await?)
}
