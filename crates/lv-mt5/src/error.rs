//! What can go wrong.

use crate::certificate::CertificateFacts;
use crate::wire::Malformed;

/// Reasons why something was not done or not learned.
///
/// If a trading function returns an error, **nothing was sent**. Texts never
/// contain a password, an account number or a key.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    /// The directory answered and does not know the server.
    #[error("the server is not in the directory")]
    ServerNotListed,
    /// The directory did not give a usable answer.
    #[error("the server directory cannot be used: {0}")]
    DirectoryUnavailable(String),
    /// The server refused the login. It is never repeated automatically.
    #[error("the server refused the login")]
    LoginRefused,
    /// The server hung up instead of answering the login. That can be a refusal,
    /// but also a server that restarts. Trying again and again with a wrong
    /// password can lock the account.
    #[error("the server hung up during the login, perhaps the account or the password is wrong")]
    LoginDropped,
    /// The caller did not accept the certificate. No login was sent.
    #[error("the certificate of {} was not accepted", .0.address)]
    CertificateRefused(Box<CertificateFacts>),
    /// There is no connection.
    #[error("the connection failed: {0}")]
    ConnectionFailed(String),
    /// The server did not answer in time.
    #[error("the server did not answer in time")]
    NoAnswer,
    /// Another trade request is still under way.
    #[error("another trade request is still under way")]
    Busy,
    /// The client was closed.
    #[error("the client is closed")]
    Closed,
    /// The server has no symbol with this name.
    #[error("unknown symbol {0}")]
    UnknownSymbol(String),
    /// There is no recent price.
    #[error("no recent price for {0}")]
    NoPrice(String),
    /// The positions are not known for certain.
    #[error("the positions are not certain: {0}")]
    NotCertain(String),
    /// The symbol cannot be traded this way.
    #[error("not tradable: {0}")]
    NotTradable(String),
    /// The last check of the caller stopped the request.
    #[error("stopped by the last check: {0}")]
    Stopped(String),
    /// A value given by the caller cannot be used.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The server sent something that does not have the known form.
    #[error("unexpected answer: {0}")]
    UnexpectedAnswer(String),
}

impl From<Malformed> for Error {
    fn from(error: Malformed) -> Self {
        Self::UnexpectedAnswer(error.0)
    }
}

/// Result with [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
