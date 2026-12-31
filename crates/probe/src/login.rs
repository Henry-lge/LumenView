use std::io::Write;
use std::sync::Arc;

use lumenview_core::{Connection, EnvLogin};
use lv_mt5::model::{Account, AccountKind, MarginMode, NewOrder, OrderPrice, Outcome, Side, Timeframe, Verdict};
use lv_mt5::transport::Address;
use lv_mt5::{Access, CertificateDecision, CertificateFacts, Error, Event, Observer, Place, Terminal};
use zeroize::Zeroizing;

use crate::{Flags, Result, clock, now};

const CANDLES: usize = 1000;
/// The whole volume was executed.
const DONE: u32 = 10_009;

/// Asks for what the environment does not tell.
pub fn credentials(env: EnvLogin) -> Result<(u64, Zeroizing<String>)> {
    let login = match env.login {
        Some(login) => login,
        None => {
            print!("Account number: ");
            std::io::stdout().flush()?;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line.trim().parse().map_err(|_| "the account number may only contain digits")?
        }
    };
    let password = match env.password {
        Some(password) => password,
        None => Zeroizing::new(rpassword::prompt_password("Password (what you type stays invisible): ")?),
    };
    if password.is_empty() {
        return Err("no password".into());
    }
    Ok((login, password))
}

fn verify(flags: &Flags) -> CertificateDecision {
    let (any, pin) = (flags.any_certificate, flags.pin.clone());
    Arc::new(move |c: &CertificateFacts| any || c.trusted || pin.as_ref() == Some(&c.fingerprint))
}

pub async fn connect(flags: &Flags, env: EnvLogin, events: impl Fn(Event) + Send + Sync + 'static) -> Result<Terminal> {
    connect_with(flags, env, events, None).await
}

pub async fn connect_with(
    flags: &Flags,
    env: EnvLogin,
    events: impl Fn(Event) + Send + Sync + 'static,
    observer: Option<Arc<dyn Observer>>,
) -> Result<Terminal> {
    let server = flags.server.clone().ok_or("--server is missing")?;
    if flags.any_certificate {
        println!("WARNING: the certificate of the server is not checked. Only use this with a demo account.");
    }
    let connection = Connection::load()?;
    let (login, password) = credentials(env)?;
    let place = match &flags.host {
        Some(address) => Place::Fixed(Address::parse(address)?),
        None => Place::Directory(connection.directory()?),
    };
    let access = Access { observer, ..Access::new(server, login, password, place, connection.key(), verify(flags)) };
    match Terminal::open(access, Arc::new(events)).await {
        Ok(client) => {
            println!("[ok] Login");
            Ok(client)
        }
        Err(Error::CertificateRefused(c)) => Err(format!(
            "The certificate of {} is not confirmed, the password was not sent.\n\
             If the fingerprint is right, go on with --cert-sha256 {}",
            c.address, c.fingerprint
        )
        .into()),
        Err(e) => Err(e.into()),
    }
}

/// Runs every check that needs no order, and reports all failures.
pub async fn login(flags: &Flags, env: EnvLogin) -> Result {
    let client = connect(flags, env, |_| {}).await?;
    let symbol = &flags.symbol;
    let mut failed = 0;
    let mut check = |what: &str, result: std::result::Result<String, Error>| match result {
        Ok(text) => println!("[ok] {what}: {text}"),
        Err(e) => {
            failed += 1;
            println!("[MISSING] {what}: {e}");
        }
    };
    let account = client.refresh_account().await.and_then(|a| {
        let balance = a.balance.ok_or_else(|| Error::UnexpectedAnswer("the balance is not a number".into()))?;
        Ok(format!("{balance:.2} {}, leverage 1:{}", a.currency, a.leverage))
    });
    check("Account", account);
    let symbols = client.instruments();
    check(
        "Symbols",
        if symbols.is_empty() {
            Err(Error::UnexpectedAnswer("empty list".into()))
        } else {
            Ok(symbols.len().to_string())
        },
    );
    if client.instrument(symbol).is_none() {
        let wanted = symbol.to_uppercase();
        let similar = symbols.iter().map(|s| s.name.as_str()).filter(|n| n.to_uppercase().contains(&wanted));
        println!("     There is no {symbol} here. Similar: {}", similar.take(5).collect::<Vec<_>>().join(", "));
    }
    client.follow([symbol]);
    let quote = client.await_price(symbol).await;
    let price = |p: Option<f64>| p.unwrap_or_default();
    check("Live price", quote.map(|q| format!("{symbol} bid {}, ask {}", price(q.bid), price(q.ask))));
    let from = now() - 2 * CANDLES as i64 * 3600;
    let candles = client.bars(symbol, Timeframe::H1, from, now() + 86_400).await;
    check(
        "Candles H1",
        candles.and_then(|c| match c.last() {
            Some(last) if c.len() >= CANDLES => {
                Ok(format!("{CANDLES}, last {}, close {}", clock(last.time), last.close))
            }
            _ => Err(Error::UnexpectedAnswer(format!("only {} of {CANDLES}", c.len()))),
        }),
    );
    client.close();
    if failed > 0 { Err(format!("{failed} of 4 checks failed").into()) } else { Ok(()) }
}

/// Opens and closes the smallest position. Only on demo accounts, and never
/// twice.
pub async fn demo_order(flags: &Flags, env: EnvLogin) -> Result {
    if !flags.confirmed {
        return Err("no order is sent without --confirm-demo-order".into());
    }
    let client = connect(flags, env, |_| {}).await?;
    let result = match client.refresh_account().await {
        Ok(account) => match require_demo(&account) {
            Ok(()) => round_trip(&client, &flags.symbol).await,
            e => e,
        },
        Err(e) => Err(e.into()),
    };
    client.close();
    result
}

fn require_demo(account: &Account) -> Result {
    if account.kind == AccountKind::Demo && account.margin_mode == MarginMode::Hedging {
        return Ok(());
    }
    Err("according to the server no demo account with hedging, no order is sent".into())
}

async fn round_trip(client: &Terminal, symbol: &str) -> Result {
    client.follow([symbol]);
    client.await_price(symbol).await?;
    let lots = client.terms(symbol).await?.lots_min.unwrap_or(0.01);
    let order = NewOrder {
        symbol: symbol.into(),
        side: Side::Buy,
        lots,
        price: OrderPrice::Market { deviation: None },
        stop_loss: None,
        take_profit: None,
        comment: "mt5probe".into(),
    };
    let done = |what: &str, reply: Outcome| -> Result<Verdict> {
        match reply {
            Outcome::Verdict(v) if v.code == DONE => Ok(v),
            other => {
                Err(format!("{what} not confirmed, please check the open positions at the broker: {other:?}").into())
            }
        }
    };
    let opened = done("Purchase", client.submit(&order).await?)?;
    let ticket = opened.ticket.ok_or("purchase without a ticket, please check the open positions at the broker")?;
    println!("[ok] Bought {lots} lots {symbol}, ticket {ticket}, price {:?}", opened.price);
    let positions = client.holdings().await?.positions;
    let position = positions.iter().find(|p| p.ticket == ticket).ok_or("position not found, please have a look")?;
    let closed = done("Closing", client.close_out(position, None, None).await?)?;
    println!("[ok] Position {ticket} closed, price {:?}", closed.price);
    Ok(())
}

#[cfg(test)]
mod tests {
    use mt5_sim::{Config as SimConfig, Server};

    use super::*;

    #[tokio::test]
    async fn orders_only_on_demo_accounts() {
        for (account_kind, margin_mode, ok) in [(1, 2, true), (0, 2, false), (2, 2, false), (1, 0, false)] {
            let config = SimConfig { account_kind, margin_mode, ..SimConfig::demo(1000, "simulation") };
            let sim = Server::start(config).await.unwrap();
            let client = client(&sim).await;
            assert_eq!(require_demo(&client.refresh_account().await.unwrap()).is_ok(), ok);
        }
    }

    async fn client(sim: &Server) -> Terminal {
        crate::simulated(sim).await
    }

    #[tokio::test]
    async fn round_trip_against_the_simulator() {
        let sim = Server::start(SimConfig::demo(1000, "simulation")).await.unwrap();
        let client = client(&sim).await;
        round_trip(&client, "EURUSD").await.unwrap();
        assert_eq!(sim.trades().len(), 2);
        assert!(client.holdings().await.unwrap().positions.is_empty());
    }
}
