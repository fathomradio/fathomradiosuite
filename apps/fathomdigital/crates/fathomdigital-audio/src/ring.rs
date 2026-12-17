#![allow(unsafe_code)]

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};

use fathomdigital_core::AudioRingBuffer;

/// Wait-free single-producer, single-consumer ring.
///
/// Capacity is rounded up to a power of two and is fully usable. `T: Copy`
/// so a slot needs no destructor. One thread may call the push methods, and
/// a different thread may call the pop methods. Crossing that rule is a
/// data race.
pub struct SpscRing<T: Copy> {
    slots: Box<[UnsafeCell<MaybeUninit<T>>]>,
    cap: usize,
    mask: usize,
    write: AtomicUsize,
    read: AtomicUsize,
}

// SAFETY: slot writes happen-before the release store on `write`, and slot
// reads happen-after the acquire load of `write`. The producer is the only
// writer of `write` and of a slot it has reserved. The consumer is the only
// writer of `read`. That protocol is what makes sharing the ring sound.
unsafe impl<T: Copy + Send> Sync for SpscRing<T> {}

impl<T: Copy> SpscRing<T> {
    /// Allocate a ring that can hold at least `capacity` values.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(2).next_power_of_two();
        let mut slots = Vec::with_capacity(cap);
        for _ in 0..cap {
            slots.push(UnsafeCell::new(MaybeUninit::uninit()));
        }
        Self {
            slots: slots.into_boxed_slice(),
            cap,
            mask: cap - 1,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    /// Capacity after power-of-two rounding.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// Values currently stored. Exact for the producer or the consumer.
    #[must_use]
    pub fn len(&self) -> usize {
        self.write
            .load(Ordering::Acquire)
            .wrapping_sub(self.read.load(Ordering::Acquire))
    }

    /// Whether [`len`](Self::len) is zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Store `sample`, or give it back when the ring is full.
    pub fn push(&self, sample: T) -> Result<(), T> {
        if self.push_slice(std::slice::from_ref(&sample)) == 1 {
            Ok(())
        } else {
            Err(sample)
        }
    }

    /// Store a prefix of `samples`. Returns how many fit.
    #[must_use]
    pub fn push_slice(&self, samples: &[T]) -> usize {
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        let free = self.cap - write.wrapping_sub(read);
        let n = samples.len().min(free);
        for (offset, sample) in samples.iter().copied().take(n).enumerate() {
            let index = write.wrapping_add(offset) & self.mask;
            // SAFETY: this index is in the free region the producer just
            // reserved. The consumer does not read it until it observes the
            // release store below. Only the producer writes it.
            unsafe {
                (*self.slots[index].get()).write(sample);
            }
        }
        self.write.store(write.wrapping_add(n), Ordering::Release);
        n
    }

    /// Take one value.
    pub fn pop(&self) -> Option<T> {
        let mut buf = [MaybeUninit::<T>::uninit()];
        if self.pop_into(&mut buf) == 1 {
            // SAFETY: `pop_into` wrote the slot.
            Some(unsafe { buf[0].assume_init() })
        } else {
            None
        }
    }

    /// Write a prefix of `out` with available values. Returns how many were written.
    #[must_use]
    pub fn pop_slice(&self, out: &mut [T]) -> usize {
        let read = self.read.load(Ordering::Relaxed);
        let write = self.write.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        let n = out.len().min(used);
        for (offset, slot) in out.iter_mut().take(n).enumerate() {
            let index = read.wrapping_add(offset) & self.mask;
            // SAFETY: the producer released `write` after filling this index,
            // and the acquire load above observed it. Only the consumer reads
            // the slot, and only once per index.
            *slot = unsafe { (*self.slots[index].get()).assume_init() };
        }
        self.read.store(read.wrapping_add(n), Ordering::Release);
        n
    }

    fn pop_into(&self, out: &mut [MaybeUninit<T>]) -> usize {
        let read = self.read.load(Ordering::Relaxed);
        let write = self.write.load(Ordering::Acquire);
        let n = out.len().min(write.wrapping_sub(read));
        for (offset, slot) in out.iter_mut().take(n).enumerate() {
            let index = read.wrapping_add(offset) & self.mask;
            // SAFETY: same exclusive-consumer argument as `pop_slice`.
            slot.write(unsafe { (*self.slots[index].get()).assume_init() });
        }
        self.read.store(read.wrapping_add(n), Ordering::Release);
        n
    }
}

impl AudioRingBuffer for SpscRing<f32> {
    fn push_samples(&self, samples: &[f32]) -> usize {
        self.push_slice(samples)
    }

    fn pop_samples(&self, out: &mut [f32]) -> usize {
        self.pop_slice(out)
    }

    fn capacity(&self) -> usize {
        SpscRing::capacity(self)
    }

    fn len(&self) -> usize {
        SpscRing::len(self)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    #[test]
    fn order_wraps_and_the_ring_reports_full() {
        let ring = SpscRing::new(3);
        assert_eq!(ring.capacity(), 4);
        assert!(ring.push(1).is_ok());
        assert!(ring.push(2).is_ok());
        assert!(ring.push(3).is_ok());
        assert!(ring.push(4).is_ok());
        assert_eq!(ring.push(5), Err(5));
        assert_eq!(ring.pop(), Some(1));
        assert!(ring.push(5).is_ok());
        assert_eq!(
            [ring.pop(), ring.pop(), ring.pop(), ring.pop()],
            [Some(2), Some(3), Some(4), Some(5)]
        );
        assert_eq!(ring.pop(), None);
    }

    #[test]
    fn slices_move_a_prefix() {
        let ring = SpscRing::new(4);
        assert_eq!(ring.push_slice(&[1, 2, 3, 4, 5]), 4);
        let mut out = [0; 8];
        assert_eq!(ring.pop_slice(&mut out), 4);
        assert_eq!(&out[..4], &[1, 2, 3, 4]);
    }

    #[test]
    fn a_producer_and_a_consumer_agree() {
        let ring = Arc::new(SpscRing::<u32>::new(128));
        let total = 32_768_u32;
        let producer = {
            let ring = Arc::clone(&ring);
            thread::spawn(move || {
                let mut next = 0_u32;
                let mut buf = [0_u32; 32];
                while next < total {
                    for (i, slot) in buf.iter_mut().enumerate() {
                        *slot = next + i as u32;
                    }
                    let mut sent = 0;
                    while sent < buf.len() {
                        sent += ring.push_slice(&buf[sent..]);
                        thread::yield_now();
                    }
                    next += buf.len() as u32;
                }
            })
        };
        let mut got = Vec::with_capacity(total as usize);
        let mut buf = [0_u32; 48];
        while got.len() < total as usize {
            let n = ring.pop_slice(&mut buf);
            got.extend_from_slice(&buf[..n]);
            if n == 0 {
                thread::yield_now();
            }
        }
        producer.join().unwrap();
        assert!(got.iter().copied().eq(0..total));
    }
}
