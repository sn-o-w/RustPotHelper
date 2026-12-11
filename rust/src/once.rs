//! A tiny lock-free `OnceLock` for `no_std`: initialised at most once, never dropped.

use alloc::boxed::Box;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

pub struct Once<T> {
    ptr: AtomicPtr<T>,
}

// SAFETY: the value is only ever handed out as a shared reference, after being published
// with release/acquire ordering.
unsafe impl<T: Send + Sync> Sync for Once<T> {}

impl<T> Once<T> {
    pub const fn new() -> Self {
        Once { ptr: AtomicPtr::new(null_mut()) }
    }

    pub fn get(&self) -> Option<&T> {
        // SAFETY: a non-null pointer always comes from Box::into_raw below and is never freed.
        unsafe { self.ptr.load(Ordering::Acquire).as_ref() }
    }

    /// Infallible variant of [`Once::get_or_try_init`].
    pub fn get_or_init(&self, init: impl FnOnce() -> T) -> &T {
        match self.get_or_try_init::<core::convert::Infallible>(|| Ok(init())) {
            Ok(v) => v,
            Err(never) => match never {},
        }
    }

    /// Returns the value, creating it with `init` on first use. When two threads race, both may
    /// run `init`, one result wins and the other is dropped.
    pub fn get_or_try_init<E>(&self, init: impl FnOnce() -> Result<T, E>) -> Result<&T, E> {
        if let Some(v) = self.get() {
            return Ok(v);
        }
        let fresh = Box::into_raw(Box::new(init()?));
        match self.ptr.compare_exchange(null_mut(), fresh, Ordering::AcqRel, Ordering::Acquire) {
            // SAFETY: `fresh` was just published and is never freed.
            Ok(_) => Ok(unsafe { &*fresh }),
            Err(winner) => {
                // SAFETY: `fresh` lost the race, nobody else saw it.
                drop(unsafe { Box::from_raw(fresh) });
                // SAFETY: `winner` is a published, never freed value.
                Ok(unsafe { &*winner })
            }
        }
    }
}

impl<T> Default for Once<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialises_once() {
        let once: Once<u32> = Once::new();
        assert!(once.get().is_none());
        assert_eq!(*once.get_or_init(|| 7), 7);
        assert_eq!(*once.get_or_init(|| 9), 7);
        assert!(Once::<u32>::new().get_or_try_init(|| Err("no")).is_err());
    }

    #[test]
    fn racing_threads_agree() {
        static ONCE: Once<usize> = Once::new();
        let seen: Vec<usize> = (0..8)
            .map(|i| std::thread::spawn(move || ONCE.get_or_init(|| i) as *const usize as usize))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        assert!(seen.windows(2).all(|w| w[0] == w[1]), "all threads must see the same value");
    }
}
