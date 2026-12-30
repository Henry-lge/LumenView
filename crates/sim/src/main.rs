//! The simulator as a program of its own, for comparisons.
//! Usage: `mt5-sim [port [ticks per second]]`. With the second argument every
//! price moves with every tick.

use std::time::Duration;

use mt5_sim::{CONTROLS, Config, Server};
use tokio::io::{AsyncBufReadExt, BufReader};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let port = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let mut config = Config { port, ..Config::demo(1000, "simulation") };
    if let Some(ticks) = std::env::args().nth(2).and_then(|t| t.parse::<u64>().ok()).filter(|t| (1..=1000).contains(t))
    {
        config.tick_every = Duration::from_millis(1000 / ticks);
        config.busy = true;
    }
    let server = Server::start(config).await?;
    println!("SIMULATION with invented prices at {}\nCommands: {CONTROLS}", server.addr());
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        server.control(&line);
    }
    // Without a terminal it runs until it is stopped.
    std::future::pending().await
}
