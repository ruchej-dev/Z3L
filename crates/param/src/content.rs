//! Content-addressable cache keys and storage.
//!
//! A derived value can be shared by every caller whose inputs have the same content. The cache
//! hashes the content with a deterministic 64-bit digest ([`ContentHasher`]) and verifies the
//! stored key with `PartialEq` before answering, so a hash collision nests two keys in one bucket
//! instead of returning the wrong value.
//!
//! The digest is a function of bytes only and is stable across processes and platforms; a caller
//! serializes or otherwise writes its parameters canonically.

use std::collections::HashMap;

/// A deterministic 64-bit content digest (FNV-1a).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContentDigest(u64);

impl ContentDigest {
    /// The digest of one byte slice.
    pub fn of_bytes(bytes: &[u8]) -> Self {
        let mut hasher = ContentHasher::new();
        hasher.write(bytes);
        hasher.finish()
    }

    /// The digest as the number the cache indexes by.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// A deterministic byte hasher used to build [`ContentDigest`]s.
///
/// FNV-1a is enough here because the cache verifies the full key after a hash match: the digest
/// selects a bucket and the key equality is what accepts the value.
#[derive(Clone, Copy, Debug)]
pub struct ContentHasher {
    state: u64,
}

impl ContentHasher {
    /// An empty hasher.
    pub const fn new() -> Self {
        Self { state: 0xcbf2_9ce4_8422_2325 }
    }

    /// Writes one byte slice into the digest.
    pub fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.state ^= u64::from(*byte);
            self.state = self.state.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    /// Writes one byte into the digest.
    pub fn write_byte(&mut self, byte: u8) {
        self.write(&[byte]);
    }

    /// Writes one little-endian 64-bit number into the digest.
    pub fn write_u64(&mut self, value: u64) {
        self.write(&value.to_le_bytes());
    }

    /// Finishes the digest.
    pub const fn finish(self) -> ContentDigest {
        ContentDigest(self.state)
    }
}

impl Default for ContentHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// A cache keyed by content digest and verified by the full key.
///
/// Two equal keys always share one entry. Two different keys with the same digest live beside each
/// other in one bucket, so the cache is collision-safe without trusting the hash.
#[derive(Clone, Debug)]
pub struct ContentCache<K, V> {
    buckets: HashMap<u64, Vec<(K, V)>>,
    len: usize,
}

impl<K, V> ContentCache<K, V> {
    /// An empty cache.
    pub fn new() -> Self {
        Self { buckets: HashMap::new(), len: 0 }
    }

    /// Number of stored entries.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the cache holds no entry.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Forgets every entry.
    pub fn clear(&mut self) {
        self.buckets.clear();
        self.len = 0;
    }

    /// Drops every entry whose digest the closure rejects.
    pub fn retain(&mut self, mut keep: impl FnMut(ContentDigest) -> bool) {
        let Self { buckets, len } = self;
        buckets.retain(|digest, bucket| {
            if keep(ContentDigest(*digest)) {
                true
            } else {
                *len = len.saturating_sub(bucket.len());
                false
            }
        });
    }
}

impl<K: PartialEq, V> ContentCache<K, V> {
    /// The value stored under `key`, or `None` when the digest or the key differs.
    pub fn get(&self, digest: ContentDigest, key: &K) -> Option<&V> {
        let bucket = self.buckets.get(&digest.value())?;
        bucket.iter().find(|(stored, _)| stored == key).map(|(_, value)| value)
    }

    /// Stores `value` under `key`, replacing an existing equal key.
    pub fn insert(&mut self, digest: ContentDigest, key: K, value: V) {
        let bucket = self.buckets.entry(digest.value()).or_default();
        if let Some((_, existing)) = bucket.iter_mut().find(|(stored, _)| stored == &key) {
            *existing = value;
            return;
        }
        bucket.push((key, value));
        self.len = self.len.saturating_add(1);
    }
}

impl<K, V> Default for ContentCache<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn equal_content_gets_one_digest_and_a_changed_byte_another() {
        let first = ContentDigest::of_bytes(b"743.125");
        let same = ContentDigest::of_bytes(b"743.125");
        let changed = ContentDigest::of_bytes(b"743.126");
        assert_eq!(first, same, "equal content hashes equally");
        assert_ne!(first, changed, "a changed parameter moves the digest");
    }

    #[test]
    fn equal_content_reaches_one_entry_and_a_new_value_invalidates_it() {
        let mut cache: ContentCache<u32, u32> = ContentCache::new();
        let one = ContentDigest::of_bytes(b"1");
        cache.insert(one, 1, 100);
        cache.insert(one, 1, 101);
        assert_eq!(cache.len(), 1, "one content, one entry");
        assert_eq!(cache.get(one, &1), Some(&101), "the replacement is what the cache answers");

        let two = ContentDigest::of_bytes(b"2");
        assert_eq!(cache.get(two, &2), None, "an unseen digest is a miss");
        cache.insert(two, 2, 200);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(two, &2), Some(&200));
    }

    #[test]
    fn a_digest_collision_keeps_both_keys_apart() {
        let mut cache: ContentCache<&str, u32> = ContentCache::new();
        let shared = ContentDigest::of_bytes(b"collision");
        cache.insert(shared, "left", 1);
        cache.insert(shared, "right", 2);
        assert_eq!(cache.len(), 2, "two different keys are two entries even at one digest");
        assert_eq!(cache.get(shared, &"left"), Some(&1));
        assert_eq!(cache.get(shared, &"right"), Some(&2));
        assert_eq!(cache.get(shared, &"absent"), None, "a different key never accepts another's value");
    }

    #[test]
    fn retaining_live_digests_drops_the_rest() {
        let mut cache: ContentCache<u8, u8> = ContentCache::new();
        let keep = ContentDigest::of_bytes(b"keep");
        let drop = ContentDigest::of_bytes(b"drop");
        cache.insert(keep, 1, 1);
        cache.insert(drop, 2, 2);
        cache.retain(|digest| digest == keep);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(keep, &1), Some(&1));
        assert_eq!(cache.get(drop, &2), None);
        cache.clear();
        assert!(cache.is_empty());
    }
}
