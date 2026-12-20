//! Bounded replay of recent blocks.
//!
//! The buffer keeps the newest blocks up to a sample budget, unchanged, so a
//! replay carries the original epoch, centre, rate, gain and UTC. A replay is
//! its own type, separate from live [`crate::Delivery`], so re-decoding a
//! selection cannot be reported as a new live observation.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::stream::Block;

#[derive(Debug)]
pub struct ReplayBuffer {
    max_samples: u64,
    held: u64,
    blocks: VecDeque<Arc<Block>>,
}

/// A selection of recent blocks from one tuning epoch, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Replay {
    pub epoch: usize,
    pub start_sample: u64,
    pub samples: u64,
    pub blocks: Vec<Arc<Block>>,
}

impl ReplayBuffer {
    /// Hold at most `max_samples` samples (at least one block is kept).
    pub fn new(max_samples: u64) -> Self {
        Self {
            max_samples: max_samples.max(1),
            held: 0,
            blocks: VecDeque::new(),
        }
    }

    pub fn held_samples(&self) -> u64 {
        self.held
    }

    /// Add a live block, dropping the oldest blocks beyond the budget.
    pub fn push(&mut self, block: Arc<Block>) {
        self.held += block.samples.len() as u64;
        self.blocks.push_back(block);
        while self.held > self.max_samples && self.blocks.len() > 1 {
            if let Some(old) = self.blocks.pop_front() {
                self.held -= old.samples.len() as u64;
            }
        }
    }

    /// The newest run of at least `samples` samples, or as many as are held,
    /// that stays within the newest epoch and has no gap or flagged
    /// discontinuity. Whole blocks are returned. `None` when empty.
    pub fn latest(&self, samples: u64) -> Option<Replay> {
        let newest = self.blocks.back()?;
        let mut picked: Vec<Arc<Block>> = Vec::new();
        let mut total = 0u64;
        for block in self.blocks.iter().rev() {
            if let Some(next) = picked.last() {
                let end = block.start_sample + block.samples.len() as u64;
                if block.epoch != newest.epoch || end != next.start_sample || next.discontinuity {
                    break;
                }
            }
            total += block.samples.len() as u64;
            picked.push(Arc::clone(block));
            if total >= samples {
                break;
            }
        }
        picked.reverse();
        Some(Replay {
            epoch: newest.epoch,
            start_sample: picked[0].start_sample,
            samples: total,
            blocks: picked,
        })
    }
}
