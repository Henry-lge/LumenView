//! Client for the MetaTrader 5 web terminal protocol.
//!
//! It logs in to a trading server, keeps the connection alive, and gives out
//! quotes, candles, contract details, positions and deals. It also sends orders.
//!
//! - [`Terminal`] is the client. Copies share one login.
//! - [`Directory`] finds the addresses of a server by its name. An [`Address`]
//!   entered by hand works without it.
//! - [`wire`] builds and reads every record, for test servers and diagnosis.
//!
//! # Keys
//! The protocol needs one key to connect, and the directory needs another key
//! and an identifier. All three have defaults in one module. To use others, set
//! [`Access::connection_key`] or pass a [`DirectoryIdentity`] to
//! [`Directory::with_endpoint`].
//!
//! # Trading
//! An error from a trading function means that nothing was sent. Once something
//! may have been sent, the result is an [`model::Outcome`], and it can be
//! "unknown". No request is ever repeated.
#![warn(missing_docs)]

mod book;
mod calendar;
mod certificate;
mod defaults;
mod directory;
mod error;
mod ledger;
pub mod model;
mod session;
mod terminal;
mod trading;
pub mod transport;
pub mod wire;

pub use book::{Depth, DepthState, Level};
pub use certificate::{CertificateDecision, CertificateFacts, Roots};
pub use directory::{Company, Directory, DirectoryIdentity, ListedServer};
pub use error::{Error, Result};
pub use session::{Event, LastCheck, Listener, Observer};
pub use terminal::{Access, Place, Terminal};
pub use transport::{Address, AddressCheck, check_address};
pub use wire::Key;
pub use zeroize::Zeroizing;
