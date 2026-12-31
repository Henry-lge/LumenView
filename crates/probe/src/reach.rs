use std::time::Duration;

use lumenview_core::Connection;
use lv_mt5::Roots;
use lv_mt5::transport::{Address, check_address};

use crate::{Flags, Result};

const LIMIT: Duration = Duration::from_secs(15);

pub async fn search(flags: &Flags) -> Result {
    let [query] = &flags.names[..] else { return Err("name exactly one broker".into()) };
    let found = Connection::load()?.directory()?.search(query).await?;
    if found.is_empty() {
        return Err(format!("no broker found for {query:?}").into());
    }
    for b in found {
        println!("{}", b.name);
        for s in b.servers {
            println!("  {}", s.name);
        }
    }
    Ok(())
}

/// Opens a secure connection to each access server and closes it again. No login
/// data is sent.
// TODO: the client does not offer yet to try the WebSocket as well.
pub async fn reach(flags: &Flags) -> Result {
    if flags.names.is_empty() {
        return Err("name at least one server".into());
    }
    let directory = Connection::load()?.directory()?;
    let mut reachable = 0;
    for name in &flags.names {
        println!("\n{name}");
        let server = match directory.find(name).await {
            Ok(s) => s,
            Err(e) => {
                println!("  Directory: {e}");
                continue;
            }
        };
        let mut any = false;
        for address in server.addresses.iter().take(flags.max) {
            any |= endpoint(address).await;
        }
        if server.addresses.len() > flags.max {
            println!("  {} further access servers not checked", server.addresses.len() - flags.max);
        }
        reachable += usize::from(any);
    }
    println!("\n{reachable} of {} servers can be reached", flags.names.len());
    Ok(())
}

async fn endpoint(address: &str) -> bool {
    let checked = async { check_address(&Address::parse(address)?, &Roots::default(), LIMIT).await };
    let found = match checked.await {
        Ok(found) => found,
        Err(e) => {
            println!("  {address:<22} not usable: {e}");
            return false;
        }
    };
    println!("  {address:<22} TLS ok, {} ms", found.connect_time.as_millis());
    let c = found.certificate;
    let checked = if c.trusted {
        "valid for this address".into()
    } else if c.other_names.is_empty() {
        "NOT verifiable".into()
    } else {
        format!("publicly valid for {}, but not for this address", c.other_names.join(", "))
    };
    println!("    Certificate {checked}\n    SHA-256 {}", c.fingerprint);
    true
}
