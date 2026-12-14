//! EXPRESS BINARY is a bit string, not an octet string.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::fmt;

pub const BINARY_MARKER: &str = "step_p21::Binary";

/// Packed big-endian bit string, with unused high bits of the first byte zero.
/// Leading zero bits are significant, including for equality and hashing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Binary {
    bit_len: usize,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid packed or Part 21 binary value")]
pub struct InvalidBinary;

impl Binary {
    /// Construct a bit string from packed, right-aligned big-endian bytes.
    ///
    /// # Errors
    /// The byte count must equal the rounded-up bit count; padding must be
    /// zero.
    pub fn new(bit_len: usize, bytes: Vec<u8>) -> Result<Self, InvalidBinary> {
        if bytes.len() != bit_len.div_ceil(8) {
            return Err(InvalidBinary);
        }
        let significant = bit_len % 8;
        if significant != 0
            && bytes.first().is_some_and(|byte| byte >> significant != 0)
        {
            return Err(InvalidBinary);
        }
        Ok(Self { bit_len, bytes })
    }

    #[must_use = "the bit count distinguishes values with leading zero bits"]
    pub const fn bit_len(&self) -> usize {
        self.bit_len
    }

    #[must_use = "the packed bytes contain the bit string"]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Construct a packed sequence from its significant bits, most significant
    /// first.
    ///
    /// # Errors
    /// Rejects iterators containing a different number of bits.
    pub fn from_bits(
        bit_len: usize,
        bits: impl IntoIterator<Item = bool>,
    ) -> Result<Self, InvalidBinary> {
        let mut bytes = vec![0; bit_len.div_ceil(8)];
        let padding = (8 - bit_len % 8) % 8;
        let mut bits = bits.into_iter();
        for index in 0..bit_len {
            if bits.next().ok_or(InvalidBinary)? {
                let position = index + padding;
                bytes[position / 8] |= 1 << (7 - position % 8);
            }
        }
        if bits.next().is_some() {
            return Err(InvalidBinary);
        }
        Self::new(bit_len, bytes)
    }

    /// Copy a bit range between right-aligned packed buffers. Move complete
    /// bytes where alignment permits, otherwise transfer runs bounded by
    /// source and destination byte boundaries rather than unpacking bits.
    fn copy_bits(
        &self,
        start: usize,
        mut count: usize,
        destination: &mut [u8],
        mut offset: usize,
    ) {
        let mut source = start + (8 - self.bit_len % 8) % 8;
        while count != 0 {
            if source.is_multiple_of(8)
                && offset.is_multiple_of(8)
                && count >= 8
            {
                let bytes = count / 8;
                let from = source / 8;
                let to = offset / 8;
                destination[to..to + bytes]
                    .copy_from_slice(&self.bytes[from..from + bytes]);
                let bits = bytes * 8;
                source += bits;
                offset += bits;
                count -= bits;
                continue;
            }
            let source_end = 8 - source % 8;
            let target_end = 8 - offset % 8;
            let take = count.min(source_end).min(target_end);
            let mask = u8::MAX >> (8 - take);
            let bits = (self.bytes[source / 8] >> (source_end - take)) & mask;
            destination[offset / 8] |= bits << (target_end - take);
            source += take;
            offset += take;
            count -= take;
        }
    }

    pub(crate) fn slice_bits(
        &self,
        start: usize,
        count: usize,
    ) -> Result<Self, InvalidBinary> {
        if start > self.bit_len || count > self.bit_len - start {
            return Err(InvalidBinary);
        }
        let mut bytes = vec![0; count.div_ceil(8)];
        let padding = (8 - count % 8) % 8;
        self.copy_bits(start, count, &mut bytes, padding);
        Self::new(count, bytes)
    }

    pub(crate) fn concat_bits(
        &self,
        other: &Self,
    ) -> Result<Self, InvalidBinary> {
        let bit_len = self
            .bit_len
            .checked_add(other.bit_len)
            .ok_or(InvalidBinary)?;
        let mut bytes = vec![0; bit_len.div_ceil(8)];
        let padding = (8 - bit_len % 8) % 8;
        self.copy_bits(0, self.bit_len, &mut bytes, padding);
        other.copy_bits(0, other.bit_len, &mut bytes, padding + self.bit_len);
        Self::new(bit_len, bytes)
    }

    /// Parse the contents of a Part 21 binary literal, without quotes.
    ///
    /// # Errors
    /// Rejects invalid hexadecimal digits, pad counts and nonzero padding.
    pub fn from_hex(encoded: &str) -> Result<Self, InvalidBinary> {
        Self::from_hex_with::<true>(encoded)
    }

    pub(crate) fn from_hex_with<const PRINT: bool>(
        encoded: &str,
    ) -> Result<Self, InvalidBinary> {
        let normalized = if PRINT {
            crate::parser::combinator::strip_print_directives(encoded)
        } else {
            std::borrow::Cow::Borrowed(encoded)
        };
        let encoded = normalized.as_ref();
        let (prefix, digits) =
            encoded.as_bytes().split_first().ok_or(InvalidBinary)?;
        let padding = match prefix {
            b'0'..=b'3' => usize::from(prefix - b'0'),
            _ => return Err(InvalidBinary),
        };
        let bit_len = digits
            .len()
            .checked_mul(4)
            .and_then(|len| len.checked_sub(padding))
            .ok_or(InvalidBinary)?;
        let mut bytes = Vec::with_capacity(digits.len().div_ceil(2));
        // An odd number of nibbles has an implicit high zero nibble.
        let pairs = if digits.len().is_multiple_of(2) {
            digits.as_chunks::<2>().0
        } else {
            let (first, rest) = digits.split_first().ok_or(InvalidBinary)?;
            bytes.push(hex(*first)?);
            rest.as_chunks::<2>().0
        };
        for &[high, low] in pairs {
            bytes.push((hex(high)? << 4) | hex(low)?);
        }
        Self::new(bit_len, bytes)
    }
}

const fn hex(byte: u8) -> Result<u8, InvalidBinary> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(InvalidBinary),
    }
}

impl fmt::Display for Binary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.bit_len.div_ceil(4);
        let padding = (4 - self.bit_len % 4) % 4;
        write!(formatter, "\"{padding}")?;
        if let Some((first, rest)) = self.bytes.split_first() {
            if digits.is_multiple_of(2) {
                write!(formatter, "{first:02X}")?;
            } else {
                write!(formatter, "{first:X}")?;
            }
            for byte in rest {
                write!(formatter, "{byte:02X}")?;
            }
        }
        formatter.write_str("\"")
    }
}

impl std::str::FromStr for Binary {
    type Err = InvalidBinary;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let encoded = text
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .ok_or(InvalidBinary)?;
        Self::from_hex(encoded)
    }
}

struct WireText<'a>(&'a Binary);

impl Serialize for WireText<'_> {
    fn serialize<S: Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self.0)
    }
}

impl Serialize for Binary {
    fn serialize<S: Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct(BINARY_MARKER, &WireText(self))
    }
}

struct BinaryVisitor;

impl<'de> de::Visitor<'de> for BinaryVisitor {
    type Value = Binary;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a Part 21 binary bit string")
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Binary, D::Error> {
        deserializer.deserialize_str(self)
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Binary, E> {
        value.parse().map_err(E::custom)
    }

    // The STEP AST can transfer packed bytes without formatting/reparsing hex.
    fn visit_seq<A: de::SeqAccess<'de>>(
        self,
        mut seq: A,
    ) -> Result<Binary, A::Error> {
        let bit_len = seq
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(0, &self))?;
        let bytes = seq
            .next_element()?
            .ok_or_else(|| de::Error::invalid_length(1, &self))?;
        Binary::new(bit_len, bytes).map_err(de::Error::custom)
    }
}

impl<'de> Deserialize<'de> for Binary {
    fn deserialize<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        deserializer.deserialize_newtype_struct(BINARY_MARKER, BinaryVisitor)
    }
}
