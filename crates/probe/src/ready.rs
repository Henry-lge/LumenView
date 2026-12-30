use std::time::{Duration, Instant};

use lumenview_api::Core;
use lumenview_core::{App, EnvLogin, Error, Options, Portfolio};

use crate::{Flags, Result, login};

/// The server tells only new prices, and often one side at a time.
const PRICE: Duration = Duration::from_secs(60);

/// Whether the program would send orders on this account. One login, reads
/// only, and tells neither the account number nor the balance.
pub async fn run(flags: &Flags, env: EnvLogin) -> Result {
    let server = flags.server.as_deref().ok_or("--server is missing")?;
    let (number, password) = login::credentials(env)?;
    let app = App::new(Options::default())?;
    let mut result = app.login(server, number, password.clone()).await;
    if let Err(Error::Certificate(c)) = &result {
        if flags.pin.as_ref() != Some(&c.sha256) {
            return Err(format!("certificate not confirmed, fingerprint {}", c.sha256).into());
        }
        app.trust(server, &c.sha256)?;
        result = app.login(server, number, password).await;
    }
    result?;
    let result = tokio::time::timeout(PRICE + Duration::from_secs(30), check(&app, &flags.symbol)).await;
    app.logout();
    result?
}

async fn check(app: &App, symbol: &str) -> Result {
    let stream = app.open_stream();
    let account: Portfolio = loop {
        if let Some(p) = stream.next().await.portfolio {
            break p;
        }
    };
    match account.blocked {
        None => println!("[ok] Orders would be possible on this account"),
        Some(why) => println!("[!] Orders are locked: {why:?}"),
    }
    let a = account.account_id.as_str();
    let _watch = app.watch(a, &[symbol.into()]).await?;
    let start = Instant::now();
    let quote = loop {
        let quote = app.quote(a, symbol).await;
        if quote.as_ref().is_ok_and(|q| !q.stale) || start.elapsed() > PRICE {
            break quote;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let after = start.elapsed().as_secs_f64();
    match quote {
        Ok(q) => {
            let age = if q.stale { "stale" } else { "current" };
            println!("{symbol}: bid {}, ask {}, {age}, after {after:.1} s", q.bid, q.ask);
        }
        Err(e) => println!("{symbol}: no price after {after:.0} s, {}", e.message),
    }
    println!("{:?}", app.contract(symbol).await?);

    let ours = |c: &Option<String>| c.as_deref().is_some_and(|c| c.starts_with("TU") || c.starts_with("TA"));
    let (own, others): (Vec<_>, Vec<_>) = account.positions.iter().partition(|p| ours(&p.position.comment));
    let hidden = |sl: bool, tp: bool| sl || tp;
    println!(
        "{} positions of other programs, {} of them with an unclear stop loss or take profit",
        others.len(),
        others.iter().filter(|p| hidden(p.unknown.sl, p.unknown.tp)).count()
    );
    for p in own {
        println!("Own position: {:?}, {:?}", p.position, p.unknown);
    }
    let (own, others): (Vec<_>, Vec<_>) = account.orders.iter().partition(|o| ours(&o.order.comment));
    println!(
        "{} pending orders of other programs, {} of them with an unclear stop loss or take profit",
        others.len(),
        others.iter().filter(|o| hidden(o.unknown.sl, o.unknown.tp)).count()
    );
    for o in own {
        println!("Own order: {:?}, {:?}", o.order, o.unknown);
    }
    println!("[ok] Only read, no order sent");
    Ok(())
}
