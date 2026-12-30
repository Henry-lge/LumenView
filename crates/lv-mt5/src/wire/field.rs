//! Fields with a fixed place inside a record.

use std::fmt;
use std::ops::Deref;

/// A value that takes the same number of bytes every time.
pub(crate) trait Field: Sized {
    const SIZE: usize;
    /// `bytes` is exactly `SIZE` long.
    fn get(bytes: &[u8]) -> Self;
    /// `bytes` is exactly `SIZE` long and zeroed.
    fn put(&self, bytes: &mut [u8]);
}

macro_rules! integer_fields {
    ($($kind:ty),*) => {$(
        impl Field for $kind {
            const SIZE: usize = size_of::<$kind>();
            fn get(bytes: &[u8]) -> Self {
                let mut raw = [0; size_of::<$kind>()];
                raw.copy_from_slice(bytes);
                <$kind>::from_le_bytes(raw)
            }
            fn put(&self, bytes: &mut [u8]) {
                bytes.copy_from_slice(&self.to_le_bytes());
            }
        }
    )*};
}
integer_fields!(u8, u16, u32, u64, i32, i64);

impl Field for f64 {
    const SIZE: usize = 8;
    fn get(bytes: &[u8]) -> Self {
        round_significant(f64::from_bits(u64::get(bytes)))
    }
    fn put(&self, bytes: &mut [u8]) {
        self.to_bits().put(bytes);
    }
}

/// Rounds to 15 significant digits, which removes the noise that servers add.
///
/// Not-a-number and infinities are returned as they are.
pub fn round_significant(value: f64) -> f64 {
    if value == 0.0 || !value.is_finite() || (value.fract() == 0.0 && value.abs() < 1e15) {
        return value;
    }
    format!("{value:.14e}").parse().unwrap_or(value)
}

/// UTF-16LE text in a field of `N` bytes.
///
/// It ends at the first zero unit or at the end of the field. Text that is too
/// long is cut off when the value is made, never inside a surrogate pair.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct Text<const N: usize>(String);

impl<const N: usize> Text<N> {
    /// Takes as much of `text` as `units` UTF-16 units and the field can hold.
    pub fn limited(text: &str, units: usize) -> Self {
        let mut room = units.min(N / 2);
        let kept = text.chars().take_while(|c| {
            let fits = *c != '\0' && c.len_utf16() <= room;
            room = if fits { room - c.len_utf16() } else { 0 };
            fits
        });
        Self(kept.collect())
    }

    /// The text as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const N: usize> From<&str> for Text<N> {
    fn from(text: &str) -> Self {
        Self::limited(text, N / 2)
    }
}

impl<const N: usize> Deref for Text<N> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl<const N: usize> fmt::Debug for Text<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<const N: usize> fmt::Display for Text<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<const N: usize> Field for Text<N> {
    const SIZE: usize = N;
    fn get(bytes: &[u8]) -> Self {
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0);
        Self(
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect(),
        )
    }
    fn put(&self, bytes: &mut [u8]) {
        write_utf16(&self.0, bytes);
    }
}

/// Writes text without keeping a second copy of it anywhere.
///
/// The caller has checked that it fits; anything beyond the field is left out.
pub(crate) fn write_utf16(text: &str, bytes: &mut [u8]) {
    for (pair, unit) in bytes
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(text.encode_utf16())
    {
        pair.copy_from_slice(&unit.to_le_bytes());
    }
}

/// Takes values from the front of a message.
pub(crate) struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    pub(crate) fn bytes(&mut self, count: usize) -> Result<&'a [u8], super::Malformed> {
        let (head, rest) = self
            .rest
            .split_at_checked(count)
            .ok_or_else(|| super::Malformed::new("the message ends inside a record"))?;
        self.rest = rest;
        Ok(head)
    }

    pub(crate) fn value<T: Field>(&mut self) -> Result<T, super::Malformed> {
        self.bytes(T::SIZE).map(T::get)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub(crate) fn finish(self) -> Result<(), super::Malformed> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(super::Malformed::new(
                "bytes are left over after the last record",
            ))
        }
    }
}

/// Declares a record of a fixed size from a table of offsets.
///
/// Bytes without a field are written as zero and ignored when reading.
macro_rules! record {
    (
        $(#[$outer:meta])*
        $name:ident [$size:literal] {
            $( $(#[$inner:meta])* $offset:literal => $field:ident : $kind:ty, )*
        }
    ) => {
        $(#[$outer])*
        #[derive(Debug, Clone, PartialEq, Default)]
        pub struct $name {
            $( $(#[$inner])* pub $field: $kind, )*
        }

        impl $name {
            /// Size of the record in bytes.
            pub const SIZE: usize = $size;

            /// Reads the record from the start of `bytes`; `None` if they are too few.
            pub fn read(bytes: &[u8]) -> Option<Self> {
                let bytes = bytes.get(..Self::SIZE)?;
                Some(Self {
                    $( $field: <$kind as $crate::wire::field::Field>::get(
                        &bytes[$offset..$offset + <$kind as $crate::wire::field::Field>::SIZE],
                    ), )*
                })
            }

            /// The record as bytes.
            pub fn write(&self) -> Vec<u8> {
                let mut bytes = vec![0; Self::SIZE];
                $( $crate::wire::field::Field::put(
                    &self.$field,
                    &mut bytes[$offset..$offset + <$kind as $crate::wire::field::Field>::SIZE],
                ); )*
                bytes
            }
        }
    };
}
pub(crate) use record;
