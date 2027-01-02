//! Decoder worker threads.
//!
//! A rescan has a few stages whose pieces are independent of each other:
//! the frames of a spectrogram, the bins the detector measures, and the
//! carriers the decoder reads. [`each`] runs such a stage on the worker
//! threads of the current [`Workers`] pool and returns the results in index
//! order, so the outcome is the same for any number of workers. Each piece
//! is owned by one worker while it runs; nothing is shared but the input.
//!
//! WebAssembly has no threads, so there every stage runs in order on the
//! calling thread.

/// A pool of decoder threads.
///
/// [`Workers::run`] runs a closure on the pool; every [`each`] inside it
/// uses the pool's threads. Outside `run`, native builds use one shared
/// pool with a thread per core.
pub struct Workers {
    count: usize,
    #[cfg(not(target_arch = "wasm32"))]
    pool: Option<rayon::ThreadPool>,
}

impl Workers {
    /// A pool of `count` threads. 0 picks [`Workers::default_count`].
    #[must_use]
    pub fn new(count: usize) -> Self {
        let count = if count == 0 {
            Self::default_count()
        } else {
            count
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(count)
                .thread_name(|k| format!("fathom-decode-{k}"))
                .build()
                .ok();
            let count = pool
                .as_ref()
                .map_or(1, rayon::ThreadPool::current_num_threads);
            Self { count, pool }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = count;
            Self { count: 1 }
        }
    }

    /// One thread per core, less one for audio input and everything else,
    /// and at least one.
    #[must_use]
    pub fn default_count() -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::thread::available_parallelism()
                .map_or(1, std::num::NonZeroUsize::get)
                .saturating_sub(1)
                .max(1)
        }
        #[cfg(target_arch = "wasm32")]
        {
            1
        }
    }

    /// Threads in the pool.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Run `work` with [`each`] spread over this pool's threads. The caller
    /// waits for it.
    pub fn run<R: Send>(&self, work: impl FnOnce() -> R + Send) -> R {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pool) = &self.pool {
            return pool.install(work);
        }
        work()
    }
}

impl Default for Workers {
    fn default() -> Self {
        Self::new(0)
    }
}

impl std::fmt::Debug for Workers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workers")
            .field("count", &self.count)
            .finish()
    }
}

/// Threads in the current pool: how many pieces of work run at once.
pub(crate) fn threads() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    {
        rayon::current_num_threads()
    }
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
}

/// `work(0..count)`, in index order, on the current pool's threads.
pub(crate) fn each<T, F>(count: usize, work: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync + Send,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        if count > 1 && rayon::current_num_threads() > 1 {
            return (0..count).into_par_iter().map(work).collect();
        }
    }
    (0..count).map(work).collect()
}

/// Like [`each`], with scratch space made once per run of pieces on a thread.
pub(crate) fn each_with<T, S, I, F>(count: usize, init: I, work: F) -> Vec<T>
where
    T: Send,
    I: Fn() -> S + Sync + Send,
    F: Fn(&mut S, usize) -> T + Sync + Send,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        if count > 1 && rayon::current_num_threads() > 1 {
            return (0..count)
                .into_par_iter()
                .map_init(&init, |s, k| work(s, k))
                .collect();
        }
    }
    let mut scratch = init();
    (0..count).map(|k| work(&mut scratch, k)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_back_in_order_on_any_pool() {
        for threads in [1, 2, 3, 5] {
            let workers = Workers::new(threads);
            assert_eq!(workers.count(), threads);
            let got = workers.run(|| each(100, |k| k * k));
            let want: Vec<usize> = (0..100).map(|k| k * k).collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn the_default_leaves_a_core_free() {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        assert_eq!(Workers::default_count(), cores.saturating_sub(1).max(1));
    }
}
