//! A cursor over the bytes of one block.
//!
//! Nothing in a Basis document is aligned and no length is trusted: every read states how many bytes
//! it wants and is answered with a refusal naming the byte when they are not there, which is what
//! lets the reader turn a hostile file into one sentence instead of a panic (§4.4).

use crate::basis::malformed;
use crate::error::ImportError;

/// A cursor over the bytes of one block's body.
///
/// The offsets it reports are offsets inside the body it was given: for an uncompressed block that
/// is the file itself, and for a compressed one it is the decompressed bytes.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    block: usize,
}

impl<'a> Reader<'a> {
    /// A cursor standing at `at` in the body of block `block`.
    pub(crate) fn new(data: &'a [u8], block: usize, at: usize) -> Self {
        Self { data, at, block }
    }

    /// Where the cursor stands.
    pub(crate) const fn at(&self) -> usize {
        self.at
    }

    /// The block this body belongs to, for a refusal that has to name it.
    pub(crate) const fn block(&self) -> usize {
        self.block
    }

    /// How many bytes are left.
    pub(crate) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.at)
    }

    /// The next `count` bytes, or the refusal that names `what` and the byte it stopped at.
    pub(crate) fn take(&mut self, count: usize, what: &str) -> Result<&'a [u8], ImportError> {
        let end = self.at.checked_add(count).ok_or_else(|| {
            malformed(self.block, self.at, format!("{what} claims {count} bytes, and the offset wraps"))
        })?;
        let slice = self.data.get(self.at..end).ok_or_else(|| {
            malformed(
                self.block,
                self.at,
                format!("{what} claims {count} bytes and the block holds {}", self.remaining()),
            )
        })?;
        self.at = end;
        Ok(slice)
    }

    /// A fixed-width value, little-endian, read whole.
    fn fixed<const N: usize>(&mut self, what: &str) -> Result<[u8; N], ImportError> {
        let slice = self.take(N, what)?;
        let mut array = [0u8; N];
        array.copy_from_slice(slice);
        Ok(array)
    }

    /// One byte.
    pub(crate) fn u8(&mut self, what: &str) -> Result<u8, ImportError> {
        self.fixed::<1>(what).map(|array| array[0])
    }

    /// An unsigned thirty-two-bit number: a count, a length or the id of a name.
    pub(crate) fn u32(&mut self, what: &str) -> Result<u32, ImportError> {
        self.fixed::<4>(what).map(u32::from_le_bytes)
    }

    /// A signed thirty-two-bit number.
    pub(crate) fn i32(&mut self, what: &str) -> Result<i32, ImportError> {
        self.fixed::<4>(what).map(i32::from_le_bytes)
    }

    /// A signed sixty-four-bit number.
    pub(crate) fn i64(&mut self, what: &str) -> Result<i64, ImportError> {
        self.fixed::<8>(what).map(i64::from_le_bytes)
    }

    /// A double.
    pub(crate) fn f64(&mut self, what: &str) -> Result<f64, ImportError> {
        self.fixed::<8>(what).map(f64::from_le_bytes)
    }

    /// A run of `chars` characters in little-endian UTF-16.
    ///
    /// The length is stated in characters, so a truncated run and a hostile one are the same
    /// refusal: the bytes it asks for are checked against the block before they are read.
    pub(crate) fn text(&mut self, chars: u32, what: &str) -> Result<String, ImportError> {
        let chars = usize::try_from(chars).unwrap_or(usize::MAX);
        let bytes = chars.checked_mul(2).ok_or_else(|| {
            malformed(self.block, self.at, format!("{what} claims {chars} characters, and the length wraps"))
        })?;
        let run = self.take(bytes, what)?;
        Ok(String::from_utf16_lossy(&units(run).collect::<Vec<_>>()))
    }

    /// A name of `bytes` bytes, which the dictionary writes in UTF-8.
    pub(crate) fn name(&mut self, bytes: u32) -> Result<String, ImportError> {
        let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
        let run = self.take(bytes, "a name")?;
        Ok(String::from_utf8_lossy(run).into_owned())
    }
}

/// The code units of a little-endian UTF-16 run, two bytes each.
///
/// A run whose length is odd is read as far as its pairs go: the caller checked the length it asked
/// for, so an odd byte count is a length that was already refused.
fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_read_that_leaves_the_body_is_a_refusal_naming_the_byte() {
        let mut reader = Reader::new(&[1u8, 2, 0, 0, 0], 3, 0);
        assert_eq!(reader.u8("a byte"), Ok(1));
        assert_eq!(reader.u32("a number"), Ok(2));
        assert!(reader.remaining() == 0);
        let error = reader.u32("the next number").expect_err("the body ended");
        assert!(matches!(error, ImportError::Basis { block: 3, offset: 5, .. }), "{error}");
        assert!(error.to_string().contains("block 3"), "{error}");
    }

    #[test]
    fn a_text_run_is_stated_in_characters_and_a_name_in_bytes() {
        let mut text = Vec::new();
        for unit in "Полка".encode_utf16() {
            text.extend_from_slice(&unit.to_le_bytes());
        }
        let mut reader = Reader::new(&text, 0, 0);
        assert_eq!(reader.text(5, "a name").expect("five characters"), "Полка");
        assert!(reader.remaining() == 0);

        let mut reader = Reader::new("Полка".as_bytes(), 0, 0);
        assert_eq!(reader.name(10).expect("ten bytes"), "Полка");
    }
}
