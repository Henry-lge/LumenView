//! The sources that need an access of the user: entered, checked, kept and
//! removed here. What was entered never comes out again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use zeroize::Zeroize;

use crate::capital::{ABILITIES, Address, Client, Credentials, RIGHTS, market_of};
use crate::rights::Answer;
use crate::{Abilities, Failure, Id, Labeled, Locked, Rights, Secret, Sentiment, Source, Vault, now};
use lumenview_api::Unfinished;

/// The user may have to unlock the store first.
const PATIENCE: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(30) };
/// Several windows ask for the same. In milliseconds.
const FRESH: i64 = 4 * 60_000;
/// Symbols of one question.
pub const MOST_SYMBOLS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kept {
    /// In the key store of the system. Other programs of the same user may be able to read it there.
    System,
    /// Only until the program ends.
    UntilExit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// No access.
    Off,
    /// There is an access, and nothing speaks against it so far.
    Ready,
    /// The last request failed.
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: Id,
    pub state: State,
    pub kept: Option<Kept>,
    /// Enough of the login to recognize it. Only for the user.
    pub account: Option<String>,
    /// When it was connected, in Unix milliseconds.
    pub since: Option<i64>,
    /// When it last answered, in Unix milliseconds.
    pub read: Option<i64>,
    /// The user wants its sentiment.
    pub sentiment: bool,
    pub abilities: Abilities,
    pub rights: Rights,
}

/// The sentiment for a symbol of the broker.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub symbol: String,
    #[serde(flatten)]
    pub sentiment: Sentiment,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub shares: Vec<Share>,
    /// Symbols that the source does not have.
    pub missing: Vec<String>,
    /// Symbols for which it is not certain what the source calls them.
    pub unknown: Vec<String>,
}

/// What a test found out.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// Of the first symbol that the source has.
    pub price: Option<f64>,
    pub reading: Reading,
}

/// In the vault, as one text.
#[derive(Serialize, Deserialize)]
struct Packed {
    login: String,
    key: String,
    password: String,
    since: i64,
    sentiment: bool,
}

struct Access {
    client: Client,
    kept: Kept,
    since: i64,
    sentiment: bool,
    failure: Option<Failure>,
    read: Option<i64>,
    /// By market, with the time of arrival. `None`: the source does not have it.
    known: HashMap<String, (i64, Option<Sentiment>)>,
}

impl Access {
    fn new(client: Client, kept: Kept, since: i64, sentiment: bool) -> Self {
        Self { client, kept, since, sentiment, failure: None, read: None, known: HashMap::new() }
    }

    fn pack(&self) -> Option<Secret> {
        let c = self.client.credentials();
        let mut packed = Packed {
            login: c.login.reveal().into(),
            key: c.key.reveal().into(),
            password: c.password.reveal().into(),
            since: self.since,
            sentiment: self.sentiment,
        };
        let text = serde_json::to_string(&packed).ok().map(Secret::new);
        for secret in [&mut packed.login, &mut packed.key, &mut packed.password] {
            secret.zeroize();
        }
        text
    }

    fn unpack(text: &Secret, address: Address) -> Option<Self> {
        let p: Packed = serde_json::from_str(text.reveal()).ok()?;
        let credentials =
            Credentials { login: Secret::new(p.login), key: Secret::new(p.key), password: Secret::new(p.password) };
        Some(Self::new(Client::new(address, credentials), Kept::System, p.since, p.sentiment))
    }

    /// `na…@example.com`
    fn account(&self) -> String {
        let login = self.client.credentials().login.reveal();
        let (name, domain) = login.split_once('@').map_or((login, None), |(n, d)| (n, Some(d)));
        let begin: String = name.chars().take(if name.chars().count() > 3 { 2 } else { 1 }).collect();
        domain.map_or_else(|| format!("{begin}…"), |d| format!("{begin}…@{d}"))
    }
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

struct Inner {
    vault: Arc<dyn Vault>,
    address: Address,
    capital: Mutex<Option<Access>>,
    /// One change of the access at a time.
    changing: tokio::sync::Mutex<()>,
    /// The jobs for the vault run in the order they were given, also those
    /// that nobody waits for any more.
    order: Arc<tokio::sync::Mutex<()>>,
}

impl Hub {
    pub fn new(vault: Arc<dyn Vault>, address: Address) -> Self {
        Self(Arc::new(Inner {
            vault,
            address,
            capital: Mutex::default(),
            changing: Default::default(),
            order: Default::default(),
        }))
    }

    fn capital(&self) -> MutexGuard<'_, Option<Access>> {
        self.0.capital.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The store of the system can wait for the user, so it gets a thread of
    /// its own and only so much time.
    async fn vault<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Vault) -> Result<T, Locked> + Send + 'static,
    ) -> Result<T, Locked> {
        let (vault, order) = (self.0.vault.clone(), self.0.order.clone());
        let job = tokio::spawn(async move {
            let _turn = order.lock().await;
            let busy = Unfinished::new();
            let work = move || {
                let _busy = busy;
                work(&*vault)
            };
            tokio::task::spawn_blocking(work).await.map_err(|_| Locked)?
        });
        timeout(PATIENCE, job).await.map_err(|_| Locked)?.map_err(|_| Locked)?
    }

    /// Takes the access that was kept earlier. Asks no source.
    pub async fn restore(&self) -> Result<(), Locked> {
        let _one = self.0.changing.lock().await;
        if self.capital().is_some() {
            return Ok(());
        }
        let Some(packed) = self.vault(|v| v.read(Id::Capital)).await? else { return Ok(()) };
        // One that cannot be read counts as none, the user enters it again.
        *self.capital() = Access::unpack(&packed, self.0.address.clone());
        Ok(())
    }

    pub fn status(&self) -> Status {
        let capital = self.capital();
        let a = capital.as_ref();
        let state = match a.map(|a| a.failure) {
            None => State::Off,
            Some(Some(f)) => State::Failed(f),
            Some(None) => State::Ready,
        };
        Status {
            id: Id::Capital,
            state,
            kept: a.map(|a| a.kept),
            account: a.map(Access::account),
            since: a.map(|a| a.since),
            read: a.and_then(|a| a.read),
            sentiment: a.is_some_and(|a| a.sentiment),
            abilities: ABILITIES,
            rights: RIGHTS,
        }
    }

    /// Whether the source accepts it, and what it has for these symbols.
    /// Keeps nothing. Without credentials it tries the access there is.
    pub async fn test(&self, credentials: Option<Credentials>, symbols: &[String]) -> Result<Checked, Failure> {
        let Some(credentials) = credentials else {
            let client = self.client()?;
            let done = check(&client, symbols).await;
            return self.noted(&client, done);
        };
        let client = Client::new(self.0.address.clone(), credentials);
        let done = check(&client, symbols).await;
        client.close().await;
        done
    }

    /// Replaces the access if the source accepts the new one. Without a store
    /// that works it is only kept until the program ends.
    pub async fn connect(&self, credentials: Credentials) -> Result<Kept, Failure> {
        let _one = self.0.changing.lock().await;
        let client = Client::new(self.0.address.clone(), credentials);
        if let Err(e) = client.open().await {
            client.close().await;
            return Err(e);
        }
        let mut new = Access::new(client, Kept::System, now(), true);
        new.read = Some(now());
        if !self.store(&new).await {
            // The former one would come back at the next start, and so would
            // this one if the store only answers later. Then this waits its
            // turn, but the user does not.
            let _ = timeout(Duration::from_secs(1), self.vault(|v| v.remove(Id::Capital))).await;
            new.kept = Kept::UntilExit;
        }
        let kept = new.kept;
        let old = self.capital().replace(new);
        if let Some(old) = old {
            old.client.close().await;
        }
        Ok(kept)
    }

    async fn store(&self, access: &Access) -> bool {
        let Some(packed) = access.pack() else { return false };
        self.vault(move |v| v.write(Id::Capital, &packed)).await.is_ok()
    }

    /// Whether the user wants the sentiment. [`Locked`] means that it only
    /// holds until the program ends.
    pub async fn turn(&self, sentiment: bool) -> Result<(), Locked> {
        let _one = self.0.changing.lock().await;
        let packed = {
            let mut capital = self.capital();
            let Some(a) = capital.as_mut() else { return Ok(()) };
            a.sentiment = sentiment;
            if a.kept == Kept::UntilExit {
                return Ok(());
            }
            a.pack().ok_or(Locked)?
        };
        self.vault(move |v| v.write(Id::Capital, &packed)).await
    }

    /// Ends the session and deletes the access. [`Locked`] means that it is
    /// not used any more but may still be in the store of the system.
    pub async fn remove(&self) -> Result<(), Locked> {
        let _one = self.0.changing.lock().await;
        let old = self.capital().take();
        if let Some(old) = old {
            old.client.close().await;
        }
        self.vault(|v| v.remove(Id::Capital)).await
    }

    /// Ask for what a list or chart shows, never for the open positions: that
    /// would tell the source about them. Its time is that of the oldest part.
    pub async fn sentiment(&self, symbols: &[String]) -> Answer<Reading> {
        let client = self.client()?;
        let begun = now();
        let (markets, unknown) = markets_of(symbols);
        let wanted: Vec<String> = {
            let capital = self.capital();
            let access = capital.as_ref().filter(|a| a.sentiment).ok_or(Failure::Unsupported)?;
            let old = |m: &String| access.known.get(m).is_none_or(|(at, _)| begun - at >= FRESH);
            let mut wanted: Vec<_> = markets.iter().map(|(_, m)| m.clone()).filter(old).collect();
            wanted.sort_unstable();
            wanted.dedup();
            wanted
        };
        if !wanted.is_empty() {
            let got = client.sentiment(&wanted).await;
            let got = self.noted(&client, got)?;
            let mut capital = self.capital();
            let access = capital.as_mut().filter(|a| a.client.is(&client)).ok_or(Failure::Rejected)?;
            let at = now();
            access.known.extend(wanted.into_iter().map(|m| (m, (at, None))));
            access.known.extend(got.into_iter().map(|s| (s.instrument.clone(), (at, Some(s)))));
        }
        let capital = self.capital();
        let access = capital.as_ref().filter(|a| a.client.is(&client)).ok_or(Failure::Rejected)?;
        let known = |market: &str| access.known.get(market);
        let at = markets.iter().filter_map(|(_, m)| known(m).map(|k| k.0)).min().unwrap_or(begun);
        let found = markets.iter().map(|(s, m)| (s.clone(), known(m).and_then(|k| k.1.clone())));
        Ok(Labeled::new(reading(found, unknown), Id::Capital, RIGHTS, at))
    }

    fn client(&self) -> Result<Client, Failure> {
        self.capital().as_ref().map(|a| a.client.clone()).ok_or(Failure::Rejected)
    }

    fn noted<T>(&self, asked: &Client, got: Result<T, Failure>) -> Result<T, Failure> {
        // It may have been replaced meanwhile.
        if let Some(a) = self.capital().as_mut().filter(|a| a.client.is(asked)) {
            match &got {
                Ok(_) => (a.failure, a.read) = (None, Some(now())),
                // That says nothing about the source.
                Err(Failure::UnknownInstrument | Failure::Unsupported) => {}
                Err(f) => a.failure = Some(*f),
            }
        }
        got
    }
}

/// Symbols with their market, and those without one.
fn markets_of(symbols: &[String]) -> (Vec<(String, String)>, Vec<String>) {
    let (mut markets, mut unknown) = (vec![], vec![]);
    for symbol in symbols.iter().take(MOST_SYMBOLS) {
        match market_of(symbol) {
            Some(m) => markets.push((symbol.clone(), m)),
            None => unknown.push(symbol.clone()),
        }
    }
    (markets, unknown)
}

fn reading(found: impl Iterator<Item = (String, Option<Sentiment>)>, unknown: Vec<String>) -> Reading {
    let mut all = Reading { unknown, ..Reading::default() };
    for (symbol, sentiment) in found {
        match sentiment {
            Some(sentiment) => all.shares.push(Share { symbol, sentiment }),
            None => all.missing.push(symbol),
        }
    }
    all
}

async fn check(client: &Client, symbols: &[String]) -> Result<Checked, Failure> {
    client.open().await?;
    let (markets, unknown) = markets_of(symbols);
    let mut wanted: Vec<_> = markets.iter().map(|(_, m)| m.clone()).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let got = if wanted.is_empty() { vec![] } else { client.sentiment(&wanted).await? };
    let of = |market: &str| got.iter().find(|s| s.instrument == market).cloned();
    let reading = reading(markets.iter().map(|(s, m)| (s.clone(), of(m))), unknown);
    let price = match reading.shares.first() {
        Some(first) => client.price(&first.sentiment.instrument).await.ok(),
        None => None,
    };
    Ok(Checked { price, reading })
}
