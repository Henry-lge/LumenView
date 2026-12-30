//! For development only: the simulated server alone, for programs that are
//! started by hand. `cargo run -p mt5-sim --example server -- [port]`
//!
//! The account is 1000 with the password "simulation", the server may have any
//! name.

use std::time::Duration;

use mt5_sim::wire::DealRecord;
use mt5_sim::{Config, Server};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let port = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let time = (now - 7 * 86_400) as u32;
    let deals = vec![DealRecord { ticket: 1, time, kind: 2, profit: 10_000.0, ..DealRecord::default() }];
    let sim = Server::start(Config { port, deals, ..Config::demo(1000, "simulation") }).await?;
    println!("{}", sim.addr());
    let mut told = (0, 0);
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (positions, orders) = sim.open();
        let now = (sim.logins(), sim.trades().len());
        if now != told {
            println!("{} logins, {} requests, open {} and {}", now.0, now.1, positions.len(), orders.len());
            told = now;
        }
    }
}
