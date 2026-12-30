use std::collections::HashSet;
use std::time::{Duration, Instant};

use lumenview_api::{Core, Deal, DealEntry};
use lumenview_core::{App, Bar, EnvLogin, Error, Options, Stream, Timeframe};

use crate::{Flags, Result, clock, login};

/// Runs the core of lumenview against a real server, without a window. It only
/// reads and remembers nothing.
pub async fn run(flags: &Flags, env: EnvLogin) -> Result {
    let server = flags.server.as_deref().ok_or("--server is missing")?;
    let (number, password) = login::credentials(env)?;
    let app = App::new(Options::default())?;
    let mut result = app.login(server, number, password.clone()).await;
    if let Err(Error::Certificate(c)) = &result {
        if flags.pin.as_ref() != Some(&c.sha256) {
            return Err(format!("certificate not confirmed, fingerprint {}", c.sha256).into());
        }
        println!("[ok] The certificate is told before the login, valid for {:?}", c.valid_for);
        app.trust(server, &c.sha256)?;
        result = app.login(server, number, password).await;
    }
    result?;
    println!("[ok] Login");
    let result = check(&app, &flags.symbol).await;
    app.logout();
    result
}

async fn check(app: &App, symbol: &str) -> Result {
    let symbols = app.symbols()?;
    let described = symbols.iter().filter(|s| !s.description.is_empty()).count();
    println!("{} symbols, {described} with a description, watchlist {:?}\n", symbols.len(), app.watchlist()?);
    for tf in Timeframe::ALL {
        let began = Instant::now();
        let newest = app.history(symbol, tf, 0, 1000).await?;
        let first = newest.first().ok_or("no candles")?.time;
        let older = app.history(symbol, tf, first, 1000).await?;
        let times: Vec<_> = older.iter().chain(&newest).map(|b| b.time).collect();
        if !times.is_sorted_by(|a, b| a < b) {
            return Err(format!("{}: candles not ascending or double", tf.name()).into());
        }
        let last = clock(newest[newest.len() - 1].time);
        let ms = began.elapsed().as_millis();
        println!(
            "{:<4} {:>4} until {last}, before that {:>4} from {}, {ms} ms",
            tf.name(),
            newest.len(),
            older.len(),
            clock(times[0])
        );
    }
    shared(app, symbol).await?;
    let stream = app.open_stream();
    stream.show_chart(symbol, Timeframe::M1, false)?;
    println!("\nLive");
    let last = follow(&stream, 15).await;
    println!("  own candle     {last:?}\n  server after   {:?}", app.history(symbol, Timeframe::M1, 0, 2).await?);
    println!("Reconnecting");
    app.reconnect()?;
    follow(&stream, 8).await;
    if let Some(offset) = app.state().clock_offset {
        println!("Clock of the server UTC{:+.2} h", offset as f64 / 3600.0);
    }
    println!("[ok] App check done, no order sent");
    Ok(())
}

/// The interface for programs. Prints how many deals look wrong, not which.
async fn shared(app: &App, symbol: &str) -> Result {
    let account = app.accounts().await?.remove(0);
    let a = account.account_id.as_str();
    let _watch = app.watch(a, &[symbol.into()]).await?;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let symbols = Core::symbols(app, a).await?;
    let info = symbols.iter().find(|s| s.name == symbol);
    println!("\nShared interface\n  Account {:?}, {info:?}", account.margin_mode);
    println!("  Price {:?}", app.quote(a, symbol).await?);
    let now = crate::now() * 1000;
    let deals = app.deals(a, now - 7 * 86_400_000, now + 86_400_000).await?;
    let count = |wrong: &dyn Fn(&Deal) -> bool| deals.iter().filter(|d| wrong(d)).count();
    println!(
        "  {} deals: symbol empty {}, symbol unknown {}, without a price {}, without lots {}, neither in nor out {}",
        deals.len(),
        count(&|d| d.symbol.is_empty()),
        count(&|d| !symbols.iter().any(|s| s.name == d.symbol)),
        count(&|d| d.price <= 0.0),
        count(&|d| d.volume <= 0.0),
        count(&|d| d.entry == DealEntry::Other),
    );
    Ok(())
}

async fn follow(stream: &Stream, seconds: u64) -> Option<Bar> {
    let (mut quotes, mut bars, mut seen, mut last) = (0, 0, HashSet::new(), None);
    let read = async {
        loop {
            let b = stream.next().await;
            quotes += b.quotes.len();
            seen.extend(b.quotes.into_iter().map(|q| q.symbol));
            if let Some(chart) = b.chart {
                bars += chart.bars.len();
                last = chart.bars.last().copied();
            }
            if let Some(s) = b.state {
                println!("  State {:?} {}", s.phase, s.error.unwrap_or_default());
            }
        }
    };
    let _: std::result::Result<(), _> = tokio::time::timeout(Duration::from_secs(seconds), read).await;
    println!("  {seconds} s: {quotes} prices for {} symbols, {bars} updates of candles", seen.len());
    last
}
