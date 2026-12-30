//! Data sources besides the broker, for the interface. What the user enters
//! goes straight into the `lumenview-feeds` crate and never comes back.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

use lumenview_feeds::capital::{Address, Credentials};
use lumenview_feeds::{Abilities, Failure, Hub, Locked, Memory, Secret, State, Status, System, mt5};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// Symbols of one question.
pub const MOST_SYMBOLS: usize = lumenview_feeds::MOST_SYMBOLS;

#[derive(Serialize)]
pub struct View {
    /// The key store of the system has not answered yet.
    waiting: bool,
    /// What the broker can do as a source.
    mt5: Abilities,
    capital: Status,
}

/// For an AI: no account, and the reason where it may not see something.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForAi {
    mt5: Abilities,
    capital: CapitalForAi,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CapitalForAi {
    state: State,
    abilities: Abilities,
    read: Option<i64>,
    /// Its data stays with the user, because the terms of the source do not clearly allow more.
    withheld: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entered {
    login: String,
    key: String,
    password: String,
}

impl Entered {
    pub fn credentials(self) -> Credentials {
        // Often pasted with a line break. A password can end with a space.
        let trimmed = |mut s: String| {
            let secret = Secret::new(s.trim().to_owned());
            s.zeroize();
            secret
        };
        Credentials { login: trimmed(self.login), key: trimmed(self.key), password: Secret::new(self.password) }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Rejected,
    Unreachable,
    Limited,
    Unexpected,
    Unsupported,
    /// The key store of the system cannot be used.
    Locked,
}

impl From<Failure> for Problem {
    fn from(f: Failure) -> Self {
        match f {
            Failure::Rejected => Self::Rejected,
            Failure::Unreachable => Self::Unreachable,
            Failure::Limited => Self::Limited,
            Failure::Unexpected => Self::Unexpected,
            Failure::UnknownInstrument | Failure::Unsupported => Self::Unsupported,
        }
    }
}

impl From<Locked> for Problem {
    fn from(_: Locked) -> Self {
        Self::Locked
    }
}

pub struct Feeds {
    hub: Hub,
    /// The key store has to be read first. It can wait for the user.
    waiting: Arc<AtomicBool>,
    begun: Once,
}

impl Feeds {
    /// Keeps nothing after the end of the program. Asks only this port of
    /// this computer, or the real source.
    pub fn in_memory(port: Option<u16>) -> Self {
        let address = port.map_or_else(Address::demo, Address::this_computer);
        Self::new(Hub::new(Arc::new(Memory::default()), address), false)
    }

    /// With the key store of the user and the real source.
    pub fn of_the_user() -> Self {
        Self::new(Hub::new(Arc::new(System), Address::demo()), true)
    }

    fn new(hub: Hub, waiting: bool) -> Self {
        Self { hub, waiting: Arc::new(AtomicBool::new(waiting)), begun: Once::new() }
    }

    /// The first call reads the key store in the background.
    pub fn hub(&self) -> &Hub {
        self.begun.call_once(|| {
            let (hub, waiting) = (self.hub.clone(), self.waiting.clone());
            tokio::spawn(async move {
                if hub.restore().await.is_err() {
                    println!(
                        "The key store of the system cannot be reached, credentials for data sources are missing."
                    );
                }
                waiting.store(false, Ordering::Release);
            });
        });
        &self.hub
    }

    pub fn view(&self) -> View {
        // First, so that an access that arrives meanwhile is asked for again.
        let waiting = self.waiting.load(Ordering::Acquire);
        View { waiting, mt5: mt5::ABILITIES, capital: self.hub().status() }
    }

    pub fn for_ai(&self) -> ForAi {
        let s = self.hub().status();
        let capital = CapitalForAi { state: s.state, abilities: s.abilities, read: s.read, withheld: !s.rights.ai };
        ForAi { mt5: mt5::ABILITIES, capital }
    }
}

/// What the interface shows of an answer.
#[derive(Serialize)]
pub struct Shown<T> {
    pub at: i64,
    #[serde(flatten)]
    pub value: T,
}
