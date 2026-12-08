//! Click ids for buttons.
//!
//! LFS gives each connection click ids 0 to 239, and a new button with a live id
//! replaces the old one. So every screen drawing on a connection leases from one
//! shared pool, or their buttons overwrite each other.

use fixedbitset::FixedBitSet;
use insim::identifiers::ClickId;

/// One connection's button click ids, 1 to 239.
pub type ClickIdPool = IdPool<1, 239>;

#[derive(Clone, Debug)]
/// Leases unique ids in `MIN..=MAX`, lowest first.
pub struct IdPool<const MIN: u8, const MAX: u8> {
    // 1 = available.
    available_ids: FixedBitSet,
}

impl<const MIN: u8, const MAX: u8> IdPool<MIN, MAX> {
    /// A pool with every id available.
    #[allow(clippy::new_without_default)] // We have no interest in Default clippy
    pub fn new() -> Self {
        let mut available_ids = FixedBitSet::with_capacity(MAX.saturating_add(1) as usize);
        // Inclusive, so not `set_range`.
        (MIN..=MAX).for_each(|i| {
            available_ids.set(i as usize, true);
        });

        Self { available_ids }
    }

    /// Lease the lowest free id, or `None` if all are taken.
    pub fn lease(&mut self) -> Option<ClickId> {
        if let Some(id) = self.available_ids.ones().next() {
            let click_id = id as u8;
            self.available_ids.set(id, false);
            Some(click_id.into())
        } else {
            None
        }
    }

    /// Return ids to the pool. Ids outside `MIN..=MAX` are ignored.
    pub fn release<'a, I>(&mut self, click_ids: &'a I)
    where
        &'a I: IntoIterator<Item = &'a ClickId>,
    {
        for click_id in click_ids.into_iter() {
            if (MIN..=MAX).contains(click_id) {
                self.available_ids.set(click_id.0 as usize, true);
            }
        }
    }

    /// Return every id.
    pub fn release_all(&mut self) {
        (MIN..=MAX).for_each(|i| {
            self.available_ids.set(i as usize, true);
        });
    }

    /// `(capacity, available, allocated)`.
    pub fn stats(&self) -> (usize, usize, usize) {
        let total_capacity = MAX as usize - MIN as usize + 1;
        let available = self.available_ids.count_ones(..);
        let allocated = total_capacity - available;
        (total_capacity, available, allocated)
    }

    /// How many ids are free.
    pub fn available_count(&self) -> usize {
        self.available_ids.count_ones(..)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_ranges_and_stats() {
        assert_eq!(IdPool::<1, 10>::new().stats(), (10, 10, 0));
        assert_eq!(IdPool::<5, 5>::new().stats(), (1, 1, 0));
        assert_eq!(IdPool::<0, 3>::new().stats(), (4, 4, 0));

        let mut pool: IdPool<10, 12> = IdPool::new();
        assert_eq!(pool.available_count(), 3);
        let id = pool.lease().unwrap();
        assert_eq!(pool.stats(), (3, 2, 1));
        assert_eq!(pool.available_count(), 2);
        pool.release(&[id]);
        assert_eq!(pool.stats(), (3, 3, 0));
    }

    #[test]
    fn leases_in_order_until_exhausted_and_reuses_lowest_released() {
        let mut pool: IdPool<1, 4> = IdPool::new();
        assert_eq!(pool.lease(), Some(ClickId(1)));
        let id2 = pool.lease().unwrap();
        let id3 = pool.lease().unwrap();
        assert_eq!(pool.lease(), Some(ClickId(4)));
        assert_eq!(pool.lease(), None);

        // Releasing middle IDs makes them available lowest-first.
        pool.release(&[id3, id2]);
        assert_eq!(pool.lease(), Some(ClickId(2)));
        assert_eq!(pool.lease(), Some(ClickId(3)));
        assert_eq!(pool.lease(), None);
    }

    #[test]
    fn ignores_out_of_range_already_available_and_empty_releases() {
        let mut pool: IdPool<5, 8> = IdPool::new();
        let id = pool.lease().unwrap();
        assert_eq!(id, ClickId(5));

        pool.release(&[ClickId(0), ClickId(4), ClickId(9), ClickId(255)]);
        pool.release(&[ClickId(6)]); // never leased
        let empty: [ClickId; 0] = [];
        pool.release(&empty);
        assert_eq!(pool.stats(), (4, 3, 1));

        pool.release(&[id]);
        assert_eq!(pool.stats(), (4, 4, 0));
    }
}
