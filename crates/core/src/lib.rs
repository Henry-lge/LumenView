//! The application behind the user interface: login, certificates, quotes,
//! candles and orders. It knows nothing about HTTP.

mod api;
mod app;
mod candles;
mod clock;
mod connection;
mod depth;
pub mod diagnosis;
pub mod dotenv;
mod error;
mod folder;
mod ids;
mod journal;
mod mt5;
mod portfolio;
mod pulse;
mod records;
mod store;
mod stream;
mod trading;

pub use app::{App, Broker, KEEP_DEPTH, KnownAccount, Options, Phase, Simulator, State, SymbolInfo};
pub use candles::Bar;
pub use connection::Connection;
pub use dotenv::EnvLogin;
pub use error::{CertificateNotice, Error, Result};
pub use folder::{config_dir, move_config_dir};
pub use ids::AccountKey;
pub use mt5::{Roots, Timeframe};
pub use portfolio::{AccountKind, Checking, Contract, Held, Portfolio, Standing, Unclear, Unknown, Waiting};
pub use pulse::{Answered, Pulse};
pub use records::{BrokerClock, Imported, ImportedTicks, Record, Records, Refilled};
pub use store::Settings;
pub use stream::{Batch, ChartBars, Quote, Stream};
pub use trading::{Blocked, Gate};
