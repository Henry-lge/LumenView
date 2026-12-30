//! The MCP server with invented prices and no broker, to try it with an AI.
//!
//! `cargo run -p lumenview-mcp --example sim` speaks MCP on stdin and stdout.

use std::sync::Arc;
use std::time::Duration;

use lumenview_guard::sim::{ACCOUNT, MemoryMarks, SimCore};
use lumenview_guard::{Guard, Policy};
use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sim = Arc::new(SimCore::default());
    let log = std::env::temp_dir().join(format!("lumenview-sim-{}.jsonl", std::process::id()));
    let guard = Guard::open(sim.clone(), &log, Arc::new(MemoryMarks::default()))?;
    guard.set_policy(ACCOUNT, Policy { enabled: true, ..Policy::default() })?;
    eprintln!("Simulation, no broker. Log: {}", log.display());

    tokio::spawn(async move {
        for n in 0..=u32::MAX {
            let bid = 1.1 + 0.002 * (f64::from(n) / 40.0).sin();
            sim.set_price("EURUSD", bid, bid + 0.0001);
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
    let server = lumenview_mcp::Server::new(guard, Default::default());
    server.serve(rmcp::transport::stdio()).await?.waiting().await?;
    Ok(())
}
