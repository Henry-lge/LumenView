use std::io;

use serde::Serialize;

use crate::mt5;

pub type Result<T> = std::result::Result<T, Error>;

/// Never contains the password or the account number.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid input")]
    Input,
    #[error("already logged in or logging in")]
    Busy,
    /// Another program uses [`crate::Options::config_dir`]. The user reads it
    /// before there is an interface.
    #[error("LumenView is running already. First close the other window or the program in the terminal.")]
    Running,
    #[error("not logged in")]
    LoggedOut,
    /// Asks for [`crate::App::trust`]. The password was not sent.
    #[error("the certificate of {} is not confirmed", .0.server)]
    Certificate(Box<CertificateNotice>),
    /// The user has to provide the connection parameters first.
    #[error("the connection parameters are missing or unusable: {0}")]
    Setup(String),
    #[error("the settings cannot be saved: {0}")]
    Store(#[from] io::Error),
    #[error(transparent)]
    Mt5(#[from] mt5::Error),
}

impl Error {
    /// For the user interface, which has the texts.
    pub fn code(&self) -> &'static str {
        use mt5::Error as M;
        match self {
            Self::Input | Self::Mt5(M::InvalidInput(_) | M::UnknownSymbol(_)) => "input",
            Self::Busy | Self::Running => "busy",
            Self::LoggedOut | Self::Mt5(M::Closed) => "loggedOut",
            Self::Certificate(_) | Self::Mt5(M::CertificateRefused(_)) => "certificate",
            Self::Setup(_) => "setup",
            Self::Mt5(M::ServerNotListed) => "notFound",
            // Hanging up is how servers refuse, too. Trying again could lock the account.
            Self::Mt5(M::LoginRefused | M::LoginDropped) => "auth",
            Self::Mt5(M::NoAnswer) => "timeout",
            Self::Mt5(_) | Self::Store(_) => "network",
        }
    }
}

/// A certificate that the user has to confirm.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateNotice {
    pub server: String,
    pub address: String,
    pub sha256: String,
    pub subject: String,
    pub issuer: String,
    pub not_after: String,
    /// The names a public authority vouches for. Servers are listed by IP
    /// address, so even a broker's genuine certificate does not match by
    /// itself.
    pub valid_for: Option<Vec<String>>,
    /// Another certificate was trusted before.
    pub changed: bool,
}
