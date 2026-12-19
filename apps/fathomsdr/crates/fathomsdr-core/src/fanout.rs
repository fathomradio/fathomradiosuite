//! Bounded per-consumer queues.
//!
//! Capture never waits for a viewer. Each subscriber has its own bounded
//! queue; when it falls behind, its oldest blocks are dropped and the next
//! delivery is a [`Delivery::Gap`] saying how much it missed. Other
//! subscribers are unaffected.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::stream::Block;

/// What a subscriber receives next.
#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    Block(Arc<Block>),
    /// Blocks dropped because this subscriber fell behind.
    Gap {
        blocks: usize,
        samples: u64,
    },
    /// The source ended or was removed. Nothing follows.
    Ended(String),
}

#[derive(Debug)]
struct Queue {
    id: u64,
    capacity: usize,
    blocks: VecDeque<Arc<Block>>,
    dropped_blocks: usize,
    dropped_samples: u64,
    ended_reported: bool,
}

/// Distributes blocks to independent subscribers.
#[derive(Debug, Default)]
pub struct Fanout {
    queues: Vec<Queue>,
    next_id: u64,
    ended: Option<String>,
}

/// Handle for one subscriber.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subscriber(u64);

impl Fanout {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a subscriber holding at most `capacity` blocks (at least 1).
    pub fn subscribe(&mut self, capacity: usize) -> Subscriber {
        let id = self.next_id;
        self.next_id += 1;
        self.queues.push(Queue {
            id,
            capacity: capacity.max(1),
            blocks: VecDeque::new(),
            dropped_blocks: 0,
            dropped_samples: 0,
            ended_reported: false,
        });
        Subscriber(id)
    }

    pub fn unsubscribe(&mut self, subscriber: Subscriber) {
        self.queues.retain(|q| q.id != subscriber.0);
    }

    pub fn subscribers(&self) -> usize {
        self.queues.len()
    }

    /// Offer a block to every subscriber. Never blocks; a full queue drops
    /// its oldest block. Ignored after [`Fanout::end`].
    pub fn publish(&mut self, block: Block) {
        if self.ended.is_some() {
            return;
        }
        let block = Arc::new(block);
        for queue in &mut self.queues {
            if queue.blocks.len() == queue.capacity {
                if let Some(old) = queue.blocks.pop_front() {
                    queue.dropped_blocks += 1;
                    queue.dropped_samples += old.samples.len() as u64;
                }
            }
            queue.blocks.push_back(Arc::clone(&block));
        }
    }

    /// Mark the source finished or removed. Subscribers drain what they hold,
    /// then receive [`Delivery::Ended`] once.
    pub fn end(&mut self, reason: impl Into<String>) {
        if self.ended.is_none() {
            self.ended = Some(reason.into());
        }
    }

    /// Next delivery for a subscriber, or `None` when nothing is waiting.
    pub fn next(&mut self, subscriber: Subscriber) -> Option<Delivery> {
        let ended = self.ended.clone();
        let queue = self.queues.iter_mut().find(|q| q.id == subscriber.0)?;
        if queue.dropped_blocks > 0 {
            let gap = Delivery::Gap {
                blocks: queue.dropped_blocks,
                samples: queue.dropped_samples,
            };
            queue.dropped_blocks = 0;
            queue.dropped_samples = 0;
            return Some(gap);
        }
        if let Some(block) = queue.blocks.pop_front() {
            return Some(Delivery::Block(block));
        }
        match ended {
            Some(reason) if !queue.ended_reported => {
                queue.ended_reported = true;
                Some(Delivery::Ended(reason))
            }
            _ => None,
        }
    }
}
