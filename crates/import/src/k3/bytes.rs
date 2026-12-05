//! Bounds-checked little-endian reads.
//!
//! Every number in a K3 file is little-endian and nothing is aligned, so a reader cannot cast the
//! bytes to a struct and must not index past them. These helpers answer `None` for a read that would
//! leave the buffer, which is what lets every caller turn a hostile file into one sentence naming
//! the byte rather than a panic (§4.4).

/// One byte at `at`.
pub(crate) fn u8_at(data: &[u8], at: usize) -> Option<u8> {
    data.get(at).copied()
}

/// An unsigned sixteen-bit integer at `at`.
pub(crate) fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let end = at.checked_add(2)?;
    let slice = data.get(at..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

/// A signed sixteen-bit integer at `at`.
pub(crate) fn i16_at(data: &[u8], at: usize) -> Option<i16> {
    u16_at(data, at).map(|value| value as i16)
}

/// An unsigned thirty-two-bit integer at `at`.
pub(crate) fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let slice = data.get(at..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// A double-precision float at `at`.
pub(crate) fn f64_at(data: &[u8], at: usize) -> Option<f64> {
    let end = at.checked_add(8)?;
    let slice = data.get(at..end)?;
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(slice);
    Some(f64::from_le_bytes(bytes))
}

/// `count` values of `width` bytes each, starting at `at`, as one slice.
pub(crate) fn run(data: &[u8], at: usize, count: usize, width: usize) -> Option<&[u8]> {
    let len = count.checked_mul(width)?;
    let end = at.checked_add(len)?;
    data.get(at..end)
}

/// The offset of an element of a run: `at + index * width`.
pub(crate) fn at(at: usize, index: usize, width: usize) -> Option<usize> {
    index.checked_mul(width)?.checked_add(at)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_read_that_leaves_the_buffer_answers_nothing() {
        let data = [1u8, 0, 2, 0, 0, 0];
        assert_eq!(u8_at(&data, 0), Some(1));
        assert_eq!(u16_at(&data, 0), Some(1));
        assert_eq!(u32_at(&data, 2), Some(2));
        assert_eq!(u16_at(&data, 5), None, "one byte short of the number");
        assert_eq!(u32_at(&data, usize::MAX), None, "an offset that would wrap");
        assert_eq!(run(&data, 2, 2, 4), None);
        assert_eq!(at(2, 3, 4), Some(14));
        assert_eq!(at(2, usize::MAX, 4), None);
    }

    #[test]
    fn a_double_reads_as_the_file_wrote_it() {
        let mut data = Vec::new();
        data.extend_from_slice(&(-18.1f64).to_le_bytes());
        assert_eq!(f64_at(&data, 0), Some(-18.1));
        assert_eq!(f64_at(&data, 1), None);
    }
}
