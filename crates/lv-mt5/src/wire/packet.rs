//! Packets, frames, key exchange and login.

use rand::RngExt;
use zeroize::{Zeroize, Zeroizing};

use super::field::{Field, Reader, write_utf16};
use super::{Key, Malformed, command};

const PACKET_HEAD: usize = 8;

fn seal(key: &Key, plain: Vec<u8>) -> Vec<u8> {
    let sealed = key.encrypt(plain);
    let mut packet = Vec::with_capacity(PACKET_HEAD + sealed.len());
    packet.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
    packet.extend_from_slice(&1u32.to_le_bytes());
    packet.extend_from_slice(&sealed);
    packet
}

fn open(key: &Key, packet: &[u8]) -> Result<Vec<u8>, Malformed> {
    let mut reader = Reader::new(packet);
    let length: u32 = reader.value()?;
    let _: u32 = reader.value()?;
    let sealed = reader.bytes(length as usize)?;
    reader.finish()?;
    key.decrypt(sealed)
}

/// A message to the server. Its body is wiped on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientFrame {
    /// Two random bytes in front of every message.
    pub salt: [u8; 2],
    /// Command number, see [`command`].
    pub command: u16,
    /// What follows.
    pub body: Vec<u8>,
}

impl Drop for ClientFrame {
    fn drop(&mut self) {
        self.body.zeroize();
    }
}

impl std::fmt::Debug for ClientFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The body can hold a password.
        write!(
            f,
            "ClientFrame({}, {} bytes)",
            self.command,
            self.body.len()
        )
    }
}

impl ClientFrame {
    /// A message with fresh random bytes.
    pub fn new(command: u16, body: Vec<u8>) -> Self {
        Self {
            salt: rand::rng().random(),
            command,
            body,
        }
    }

    /// The whole encrypted packet.
    pub fn seal(&self, key: &Key) -> Vec<u8> {
        // Room for the padding as well, so that nothing is copied again.
        let mut plain = Vec::with_capacity(4 + self.body.len() + 16);
        plain.extend_from_slice(&self.salt);
        plain.extend_from_slice(&self.command.to_le_bytes());
        plain.extend_from_slice(&self.body);
        seal(key, plain)
    }

    /// Reads a packet, as a server does.
    pub fn open(key: &Key, packet: &[u8]) -> Result<Self, Malformed> {
        let plain = Zeroizing::new(open(key, packet)?);
        let mut reader = Reader::new(&plain);
        let salt = reader.bytes(2)?;
        Ok(Self {
            salt: [salt[0], salt[1]],
            command: reader.value()?,
            body: plain[4..].to_vec(),
        })
    }
}

/// A message from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFrame {
    /// Command number, see [`command`].
    pub command: u16,
    /// Result code, normally 0.
    pub code: u8,
    /// What follows.
    pub body: Vec<u8>,
}

impl ServerFrame {
    /// The whole encrypted packet, as a server sends it.
    pub fn seal(&self, key: &Key) -> Vec<u8> {
        let mut plain = Vec::with_capacity(5 + self.body.len() + 16);
        plain.extend_from_slice(&[0, 0]);
        plain.extend_from_slice(&self.command.to_le_bytes());
        plain.push(self.code);
        plain.extend_from_slice(&self.body);
        seal(key, plain)
    }

    /// Reads a packet.
    pub fn open(key: &Key, packet: &[u8]) -> Result<Self, Malformed> {
        let plain = open(key, packet)?;
        let mut reader = Reader::new(&plain);
        reader.bytes(2)?;
        Ok(Self {
            command: reader.value()?,
            code: reader.value()?,
            body: plain[5..].to_vec(),
        })
    }
}

/// The question that starts a connection. Seal it with the handshake key.
pub fn key_question() -> ClientFrame {
    ClientFrame::new(command::KEY_EXCHANGE, vec![0; 64])
}

/// Size of the body that brings the session key.
pub const KEY_ANSWER_SIZE: usize = 98;

/// Body of the answer that brings the session key.
pub fn key_answer(key: &Key) -> Vec<u8> {
    let mut body = vec![0; KEY_ANSWER_SIZE];
    body[66..].copy_from_slice(key.bytes());
    body
}

/// Takes the session key out of the answer.
pub fn read_key_answer(frame: &ServerFrame) -> Result<Key, Malformed> {
    if frame.command != command::KEY_EXCHANGE || frame.code != 0 {
        return Err(Malformed::new("the server did not answer the key exchange"));
    }
    if frame.body.len() != KEY_ANSWER_SIZE {
        return Err(Malformed::new(
            "the answer to the key exchange has a wrong length",
        ));
    }
    let mut key = [0; 32];
    key.copy_from_slice(&frame.body[66..]);
    Ok(Key::new(key))
}

/// Body of the login. The password is wiped on drop.
pub struct LoginForm {
    /// Account number.
    pub account: u64,
    /// Password.
    pub password: Zeroizing<String>,
    /// Name of the server.
    pub server: String,
}

impl LoginForm {
    /// Size of the body in bytes.
    pub const SIZE: usize = 912;
    /// Longest password in UTF-16 units.
    pub const PASSWORD_UNITS: usize = 236;
    /// Longest server name in UTF-16 units.
    pub const SERVER_UNITS: usize = 128;

    /// Builds the body from its parts, without copying the password elsewhere.
    pub fn build(account: u64, password: &str, server: &str) -> Result<Vec<u8>, Malformed> {
        let units = server.encode_utf16().count();
        if units > Self::SERVER_UNITS {
            return Err(Malformed::new("the server name is too long"));
        }
        if password.encode_utf16().count() > Self::PASSWORD_UNITS {
            return Err(Malformed::new("the password is too long"));
        }
        let mut body = vec![0; Self::SIZE];
        write_utf16(password, &mut body[4..476]);
        (units as u32).put(&mut body[476..480]);
        write_utf16(server, &mut body[480..736]);
        account.put(&mut body[736..744]);
        Ok(body)
    }

    /// Reads the body, as a server does.
    pub fn read(body: &[u8]) -> Result<Self, Malformed> {
        if body.len() != Self::SIZE {
            return Err(Malformed::new("the login has a wrong length"));
        }
        let units = u32::get(&body[476..480]) as usize;
        if units > Self::SERVER_UNITS {
            return Err(Malformed::new("the server name is too long"));
        }
        Ok(Self {
            account: u64::get(&body[736..744]),
            password: Zeroizing::new(super::Text::<472>::get(&body[4..476]).to_string()),
            server: super::Text::<256>::get(&body[480..736]).to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_question_with_the_usual_key() {
        let mut question = key_question();
        question.salt = [0x11, 0x22];
        let packet = question.seal(&crate::defaults::CONNECTION_KEY);
        let want = concat!(
            "00000000000000000000000000000000000000000000000000000000000000000000000000000000",
            "00000000000000000000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000",
        );
        assert_eq!(crate::certificate::hex(&packet), want);
    }
}
