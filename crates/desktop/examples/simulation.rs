//! For development only: the window with invented prices.
//!
//! `cargo run -p lumenview-desktop --example simulation`

use std::error::Error;

use lumenview_core::{App, Options, Simulator};
use lumenview_desktop::{Run, run};
use mt5_sim::{CONTROLS, Config, Server};

const SERVER: &str = "Simulation-Demo";
const LOGIN: u64 = 1000;
const PASSWORD: &str = "simulation";

fn main() -> Result<(), Box<dyn Error>> {
    let env = std::env::args().any(|a| a == "--env");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let sim = runtime.block_on(Server::start(Config::demo(LOGIN, PASSWORD)))?;
    let simulator = Some(Simulator { server: SERVER.into(), address: sim.addr() });
    println!("SIMULATION with invented prices. Server {SERVER}, account {LOGIN}, password {PASSWORD}");
    println!("Commands: {CONTROLS}");
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            sim.control(&line);
        }
        // Keep the simulator without a terminal, too.
        std::mem::forget(sim);
    });
    run(runtime.handle(), Run { env, ai: Some(Default::default()), simulation: true }, || {
        Ok(App::new(Options { simulator, ..Options::default() })?)
    })
}
