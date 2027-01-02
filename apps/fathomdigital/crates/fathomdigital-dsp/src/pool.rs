/// Run `f` on every item.
///
/// Two or more items use the Rayon pool on native targets, and the result
/// stays in input order. A single item, and every wasm32 build, runs inline.
pub fn map_parallel<T, R, F>(items: &mut [T], f: F) -> Vec<R>
where
    T: Send,
    R: Send,
    F: Fn(&mut T) -> R + Sync + Send,
{
    #[cfg(target_arch = "wasm32")]
    {
        return items.iter_mut().map(f).collect();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if items.len() < 2 {
            return items.iter_mut().map(f).collect();
        }
        use rayon::prelude::*;
        items.par_iter_mut().map(f).collect()
    }
}
