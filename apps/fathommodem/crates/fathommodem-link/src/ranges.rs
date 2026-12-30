// SPDX-License-Identifier: GPL-2.0-or-later

//! Sets of byte ranges.

use alloc::vec::Vec;

/// A set of half-open byte ranges, kept sorted and merged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RangeSet {
    ranges: Vec<(u32, u32)>,
}

impl RangeSet {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add `start..end`.
    pub fn insert(&mut self, start: u32, end: u32) {
        if start >= end {
            return;
        }
        let (mut start, mut end) = (start, end);
        // Every range that touches or overlaps the new one merges into it.
        let first = self.ranges.partition_point(|&(_, e)| e < start);
        let mut last = first;
        while last < self.ranges.len() && self.ranges[last].0 <= end {
            start = start.min(self.ranges[last].0);
            end = end.max(self.ranges[last].1);
            last += 1;
        }
        self.ranges.splice(first..last, [(start, end)]);
    }

    /// Whether every byte of `start..end` is in the set.
    #[must_use]
    pub fn contains(&self, start: u32, end: u32) -> bool {
        if start >= end {
            return true;
        }
        let i = self.ranges.partition_point(|&(_, e)| e <= start);
        self.ranges
            .get(i)
            .is_some_and(|&(s, e)| s <= start && end <= e)
    }

    /// Length of the run of bytes from 0 that are all in the set.
    #[must_use]
    pub fn prefix(&self) -> u32 {
        match self.ranges.first() {
            Some(&(0, end)) => end,
            _ => 0,
        }
    }

    /// The ranges of `0..limit` that are not in the set, in order.
    pub fn gaps(&self, limit: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let mut pos = 0;
        let mut iter = self.ranges.iter();
        core::iter::from_fn(move || loop {
            if pos >= limit {
                return None;
            }
            match iter.next() {
                Some(&(s, e)) => {
                    let gap = (pos, s.min(limit));
                    pos = pos.max(e);
                    if gap.0 < gap.1 {
                        return Some(gap);
                    }
                }
                None => {
                    let gap = (pos, limit);
                    pos = limit;
                    return Some(gap);
                }
            }
        })
    }

    /// Number of separate ranges.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::RangeSet;

    #[test]
    fn merges_and_finds_gaps() {
        let mut set = RangeSet::new();
        set.insert(10, 20);
        set.insert(30, 40);
        set.insert(0, 5);
        assert_eq!(set.len(), 3);
        assert_eq!(set.prefix(), 5);
        let gaps: Vec<_> = set.gaps(50).collect();
        assert_eq!(gaps, [(5, 10), (20, 30), (40, 50)]);
        set.insert(5, 10);
        set.insert(18, 31);
        assert_eq!(set.len(), 1);
        assert_eq!(set.prefix(), 40);
        assert!(set.contains(0, 40));
        assert!(!set.contains(39, 41));
        assert_eq!(set.gaps(40).count(), 0);
        assert_eq!(set.gaps(45).collect::<Vec<_>>(), [(40, 45)]);
    }

    #[test]
    fn matches_a_bitmap() {
        let mut set = RangeSet::new();
        let mut bits = [false; 200];
        let mut state = 12_345u32;
        for _ in 0..60 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let start = (state >> 8) % 190;
            let len = (state >> 20) % 12;
            set.insert(start, start + len);
            for b in &mut bits[start as usize..(start + len) as usize] {
                *b = true;
            }
            for s in 0..200u32 {
                assert_eq!(set.contains(s, s + 1), bits[s as usize]);
            }
            let missing: usize = set.gaps(200).map(|(s, e)| (e - s) as usize).sum();
            assert_eq!(missing, bits.iter().filter(|&&b| !b).count());
        }
    }
}
