use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct MintedMaterial {
    pub raw_keyset: Vec<u8>,
    pub payload: Vec<u8>,
    pub token_data: Vec<u8>,
}

struct CacheEntry {
    code: i32,
    input: Vec<u8>,
    material: Arc<MintedMaterial>,
    expires_at: Instant,
}

/// LRU + TTL cache using a monotonic clock (Instant).
/// Stores MintedMaterial (not the ciphertext), so each response gets
/// a fresh random 12B IV encrypted with AES-GCM in <2 µs.
pub struct MaterialCache {
    inner: Mutex<VecDeque<CacheEntry>>,
    max_entries: usize,
    ttl: Duration,
}

impl MaterialCache {
    pub const fn new(max_entries: usize, ttl: Duration) -> Self {
        Self {
            inner: Mutex::new(VecDeque::new()),
            max_entries,
            ttl,
        }
    }

    pub fn get(&self, code: i32, input: &[u8]) -> Option<Arc<MintedMaterial>> {
        let now = Instant::now();
        let mut guard = self.inner.lock();
        if let Some(pos) = guard
            .iter()
            .position(|e| e.code == code && e.input.as_slice() == input)
        {
            if guard[pos].expires_at > now {
                if let Some(entry) = guard.remove(pos) {
                    let mat = Arc::clone(&entry.material);
                    guard.push_back(entry);
                    return Some(mat);
                }
            } else {
                guard.remove(pos);
            }
        }
        None
    }

    pub fn insert(&self, code: i32, input: Vec<u8>, material: Arc<MintedMaterial>) {
        let expires_at = Instant::now() + self.ttl;
        let mut guard = self.inner.lock();
        if let Some(pos) = guard
            .iter()
            .position(|e| e.code == code && e.input == input)
        {
            guard.remove(pos);
        } else if guard.len() >= self.max_entries {
            guard.pop_front();
        }
        guard.push_back(CacheEntry {
            code,
            input,
            material,
            expires_at,
        });
    }
}