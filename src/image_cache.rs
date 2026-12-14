//! Application-owned decoded pixels. Compressed files and download lifetimes
//! stay with the application, and eviction never invalidates a displayed frame.
use crate::ZsImageFrame;
use std::{
    collections::{BTreeMap, HashMap},
    hash::Hash,
};

/// A least-recently-used cache bounded by decoded bytes and an optional entry
/// limit. Each key is charged for its full pixel buffer, even for shared frames.
/// References held by a View or application are outside the cache budget.
#[derive(Debug)]
pub struct ZsImageFrameCache<K> {
    frames: HashMap<K, (u64, ZsImageFrame)>,
    order: BTreeMap<u64, K>,
    clock: u64,
    bytes: usize,
    limit: usize,
    max_entries: usize,
}

impl<K: Clone + Eq + Hash> ZsImageFrameCache<K> {
    /// A zero budget disables retention without disabling decoding.
    pub fn new(max_decoded_bytes: usize) -> Self {
        Self::with_limits(max_decoded_bytes, usize::MAX)
    }

    /// Also bounds bookkeeping when caching many small images.
    pub fn with_limits(max_decoded_bytes: usize, max_entries: usize) -> Self {
        Self {
            frames: HashMap::new(),
            order: BTreeMap::new(),
            clock: 0,
            bytes: 0,
            limit: max_decoded_bytes,
            max_entries,
        }
    }

    /// Bytes retained by cache entries, excluding keys and bookkeeping.
    pub fn decoded_bytes(&self) -> usize {
        self.bytes
    }
    /// Current maximum retained pixel bytes.
    pub fn byte_budget(&self) -> usize {
        self.limit
    }
    /// Number of retained frames.
    pub fn len(&self) -> usize {
        self.frames.len()
    }
    /// Whether there are no retained frames.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    fn tick(&mut self) -> u64 {
        if self.clock == u64::MAX {
            self.clock = 0;
            for (_, key) in std::mem::take(&mut self.order) {
                self.clock += 1;
                self.frames.get_mut(&key).unwrap().0 = self.clock;
                self.order.insert(self.clock, key);
            }
        }
        self.clock += 1;
        self.clock
    }

    /// Returns a shared frame and marks it as recently used.
    pub fn get(&mut self, key: &K) -> Option<ZsImageFrame> {
        let next = self.tick();
        let (stamp, frame) = self.frames.get_mut(key)?;
        let key = self
            .order
            .remove(stamp)
            .expect("frame has an eviction record");
        self.order.insert(next, key);
        *stamp = next;
        Some(frame.clone())
    }

    /// Retains the new version when it fits. An oversized replacement removes
    /// its obsolete version and leaves unrelated entries alone.
    pub fn insert(&mut self, key: K, frame: ZsImageFrame) -> bool {
        self.remove(&key);
        let bytes = frame.decoded_bytes();
        if self.max_entries == 0 || bytes > self.limit {
            return false;
        }
        self.trim(self.limit - bytes, self.max_entries - 1);
        let stamp = self.tick();
        self.order.insert(stamp, key.clone());
        self.frames.insert(key, (stamp, frame));
        self.bytes += bytes;
        true
    }

    /// Executes the decoder only on a miss. Errors leave resident frames intact.
    /// A successfully decoded image larger than the budget is returned uncached.
    pub fn get_or_try_insert_with<E>(
        &mut self,
        key: K,
        decode: impl FnOnce() -> Result<ZsImageFrame, E>,
    ) -> Result<ZsImageFrame, E> {
        if let Some(frame) = self.get(&key) {
            return Ok(frame);
        }
        let frame = decode()?;
        self.insert(key, frame.clone());
        Ok(frame)
    }

    /// Drops an obsolete revision without decoding a replacement.
    pub fn remove(&mut self, key: &K) -> Option<ZsImageFrame> {
        let (stamp, frame) = self.frames.remove(key)?;
        self.order.remove(&stamp);
        self.bytes -= frame.decoded_bytes();
        Some(frame)
    }

    /// Immediately evicts the least recently used frames until the new budget fits.
    pub fn set_byte_budget(&mut self, max_decoded_bytes: usize) {
        self.limit = max_decoded_bytes;
        self.trim(self.limit, self.max_entries);
        self.frames.shrink_to_fit();
    }

    fn trim(&mut self, max_bytes: usize, max_entries: usize) {
        while self.bytes > max_bytes || self.len() > max_entries {
            let (_, key) = self.order.pop_first().expect("nonempty frame cache");
            let (_, frame) = self
                .frames
                .remove(&key)
                .expect("eviction record has a frame");
            self.bytes -= frame.decoded_bytes();
        }
    }

    /// Releases all cache-owned storage, keeping the configured limits.
    pub fn clear(&mut self) {
        *self = Self::with_limits(self.limit, self.max_entries);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(id: u64, width: u32) -> ZsImageFrame {
        ZsImageFrame::from_rgba8(
            crate::ZsImageFrameId(id),
            width,
            1,
            vec![255; width as usize * 4],
        )
        .unwrap()
    }
    #[test]
    fn lru_budget_keeps_visible_clones_alive_and_avoids_redecode() {
        let mut cache = ZsImageFrameCache::with_limits(24, 2);
        let shown = cache
            .get_or_try_insert_with(1, || Ok::<_, ()>(frame(1, 3)))
            .unwrap();
        cache.insert(2, frame(2, 2));
        let hit = cache
            .get_or_try_insert_with::<()>(1, || panic!("duplicate decode"))
            .unwrap();
        assert!(hit.is_same_frame(&shown));
        cache.insert(3, frame(3, 2));
        assert!(cache.get(&2).is_none());
        assert_eq!(cache.decoded_bytes(), 20);
        cache.set_byte_budget(8);
        assert!(cache.get(&1).is_none());
        assert_eq!(shown.premultiplied_bgra8(), &[255; 12]);
        assert_eq!(cache.decoded_bytes(), 8);
        let missing = cache.get_or_try_insert_with(4, || Err("invalid png"));
        assert_eq!(missing.unwrap_err(), "invalid png");
        assert_eq!(cache.len(), 1);
        assert!(!cache.insert(3, frame(3, 4)));
        assert!(cache.is_empty());
        cache.set_byte_budget(0);
        assert_eq!(
            cache
                .get_or_try_insert_with(3, || Ok::<_, ()>(frame(3, 2)))
                .unwrap()
                .width(),
            2
        );
        assert!(cache.is_empty());
    }

    #[test]
    fn repeated_replacement_and_clock_rollover_keep_one_record_per_key() {
        let mut cache = ZsImageFrameCache::with_limits(64, 2);
        for id in 0..1000 {
            cache.insert(id % 3, frame(id, 2));
            assert!(cache.len() <= 2);
            assert_eq!(cache.len(), cache.order.len());
            assert_eq!(cache.len() * 8, cache.decoded_bytes());
        }
        cache.clock = u64::MAX;
        assert!(cache.get(&2).is_some());
        cache.insert(1, frame(1, 4));
        assert!(cache.get(&0).is_none());
        assert_eq!(cache.decoded_bytes(), 24);
        cache.clear();
        assert_eq!(cache.decoded_bytes(), 0);
    }
}
