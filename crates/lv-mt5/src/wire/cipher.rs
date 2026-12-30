//! AES-256 in CBC mode with an all-zero start vector and PKCS#7 padding.

use std::fmt;

use aes::Aes256;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::NoPadding};
use zeroize::{Zeroize, ZeroizeOnDrop};

use super::Malformed;

const BLOCK: usize = 16;

/// A 32 byte key. It is wiped on drop and never printed.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct Key([u8; 32]);

impl Key {
    /// Uses `bytes` as the key.
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Reads a key from 64 hexadecimal digits.
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.trim().as_bytes();
        if digits.len() != 64 {
            return None;
        }
        let mut key = Self([0; 32]);
        for (byte, pair) in key.0.iter_mut().zip(digits.as_chunks::<2>().0) {
            let digit = |c: u8| char::from(c).to_digit(16);
            *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
        }
        Some(key)
    }

    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Encrypts in place, so that the plain bytes do not stay in memory.
    pub fn encrypt(&self, mut plain: Vec<u8>) -> Vec<u8> {
        let length = plain.len();
        let padding = BLOCK - length % BLOCK;
        if plain.capacity() < length + padding {
            // Growing would leave a copy of the plain bytes behind.
            let mut larger = Vec::with_capacity(length + padding);
            larger.extend_from_slice(&plain);
            plain.zeroize();
            plain = larger;
        }
        plain.resize(length + padding, padding as u8);
        let total = plain.len();
        cbc::Encryptor::<Aes256>::new(&self.0.into(), &[0; BLOCK].into())
            .encrypt_padded::<NoPadding>(&mut plain, total)
            .expect("the length is a multiple of the block size");
        plain
    }

    /// Decrypts. Bytes whose padding is not valid are returned as they are.
    pub fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, Malformed> {
        if sealed.is_empty() || !sealed.len().is_multiple_of(BLOCK) {
            return Err(Malformed::new(
                "the encrypted part has an impossible length",
            ));
        }
        let mut plain = sealed.to_vec();
        cbc::Decryptor::<Aes256>::new(&self.0.into(), &[0; BLOCK].into())
            .decrypt_padded::<NoPadding>(&mut plain)
            .expect("the length is a multiple of the block size");
        let padding = usize::from(plain[plain.len() - 1]);
        if (1..=BLOCK).contains(&padding) {
            let start = plain.len() - padding;
            if plain[start..]
                .iter()
                .all(|byte| usize::from(*byte) == padding)
            {
                plain.truncate(start);
            }
        }
        Ok(plain)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(…)")
    }
}
