//! Port of `Raven.Client/Http/HttpCache.cs`: response bodies by URL with the change vector
//! from their `ETag`, replayed when the server answers `304 Not Modified`.
//!
//! C# stores blittable copies in unmanaged buffers with manual reference counts; here an
//! item is an `Arc` holding [`Bytes`], so a [`ReleaseCacheItem`] simply keeps it alive.

use bytes::Bytes;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Port of `HttpCache.NotFoundResponse`: the change vector stored for cached 404 responses.
pub(crate) const NOT_FOUND_RESPONSE: &str = "404 Response";

/// The HTTP cache of a request executor.
#[derive(Debug)]
pub struct HttpCache {
    items: Mutex<HashMap<String, Arc<HttpCacheItem>>>,
    max_size: u64,
    total_size: AtomicU64,
    generation: AtomicI32,
    is_free_space_running: AtomicBool,
    disabled: bool,
}

/// A cached response.
#[derive(Debug)]
pub struct HttpCacheItem {
    change_vector: String,
    payload: Option<Bytes>,
    last_server_update: Mutex<Instant>,
    flags: HttpCacheItemFlags,
    generation: AtomicI32,
}

/// Port of `HttpCache.ItemFlags`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct HttpCacheItemFlags {
    /// `NotFound`: a cached 404.
    pub not_found: bool,
    /// `AggressivelyCached`: stored while aggressive caching was on.
    pub aggressively_cached: bool,
}

impl HttpCacheItem {
    /// The change vector from the response's `ETag` (or `"404 Response"`).
    pub fn change_vector(&self) -> &str {
        &self.change_vector
    }

    /// The cached body; `None` for a cached 404.
    pub fn payload(&self) -> Option<&Bytes> {
        self.payload.as_ref()
    }

    /// The item's flags.
    pub fn flags(&self) -> HttpCacheItemFlags {
        self.flags
    }

    fn last_server_update(&self) -> Instant {
        *self
            .last_server_update
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn size(&self) -> u64 {
        self.payload.as_ref().map_or(0, |p| p.len() as u64)
    }
}

/// Port of `HttpCache.ReleaseCacheItem`: the result of [`HttpCache::get`], empty when the URL
/// isn't cached.
#[derive(Debug, Default)]
pub struct ReleaseCacheItem {
    item: Option<Arc<HttpCacheItem>>,
    cache_generation: i32,
}

impl ReleaseCacheItem {
    /// The cached item, if there is one.
    pub fn item(&self) -> Option<&HttpCacheItem> {
        self.item.as_deref()
    }

    /// The cached change vector, sent as `If-None-Match`.
    pub fn change_vector(&self) -> Option<&str> {
        self.item.as_deref().map(HttpCacheItem::change_vector)
    }

    /// The cached body.
    pub fn payload(&self) -> Option<&Bytes> {
        self.item.as_deref().and_then(HttpCacheItem::payload)
    }

    /// Time since the server last confirmed the item; `Duration::MAX` when empty.
    pub fn age(&self) -> Duration {
        match &self.item {
            Some(item) => item.last_server_update().elapsed(),
            None => Duration::MAX,
        }
    }

    /// Whether the cache generation moved since the item was stored or confirmed (the
    /// Changes API saw a modification).
    pub fn might_have_been_modified(&self) -> bool {
        self.item
            .as_deref()
            .is_some_and(|item| item.generation.load(Ordering::Relaxed) != self.cache_generation)
    }

    /// Port of `NotModified`: the server confirmed the item (HTTP 304).
    pub fn not_modified(&self) {
        if let Some(item) = &self.item {
            item.generation
                .store(self.cache_generation, Ordering::Relaxed);
            *item
                .last_server_update
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
        }
    }
}

impl HttpCache {
    /// A cache holding up to about `max_size` bytes.
    pub fn new(max_size: u64) -> Self {
        Self {
            items: Mutex::new(HashMap::new()),
            max_size,
            total_size: AtomicU64::new(0),
            generation: AtomicI32::new(0),
            is_free_space_running: AtomicBool::new(false),
            disabled: false,
        }
    }

    /// A cache that stores nothing, passed to commands whose session turned caching off (C#
    /// sets `CanCache = false` on the command instead).
    pub(crate) fn disabled() -> Self {
        Self {
            disabled: true,
            ..Self::new(0)
        }
    }

    /// Port of `NumberOfItems`.
    pub fn number_of_items(&self) -> usize {
        self.lock().len()
    }

    /// Port of `Generation`: incremented when cached items might be stale.
    pub fn generation(&self) -> i32 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Increments [`generation`](Self::generation) (C# does `Interlocked.Increment` on the
    /// field from the Changes API and aggressive caching).
    pub fn increment_generation(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Port of `Set`: stores a response body with its change vector.
    pub fn set(&self, url: &str, change_vector: &str, result: Bytes) {
        if self.disabled {
            return;
        }
        let size = result.len() as u64;
        let total = self.total_size.fetch_add(size, Ordering::Relaxed) + size;
        let item = HttpCacheItem {
            change_vector: change_vector.to_owned(),
            payload: Some(result),
            last_server_update: Mutex::new(Instant::now()),
            flags: HttpCacheItemFlags::default(),
            generation: AtomicI32::new(self.generation()),
        };
        self.insert(url, item);
        if total > self.max_size {
            self.free_space();
        }
    }

    /// Port of `SetNotFound`: remembers that the URL returned 404.
    pub fn set_not_found(&self, url: &str, aggressively_cached: bool) {
        let item = HttpCacheItem {
            change_vector: NOT_FOUND_RESPONSE.to_owned(),
            payload: None,
            last_server_update: Mutex::new(Instant::now()),
            flags: HttpCacheItemFlags {
                not_found: true,
                aggressively_cached,
            },
            generation: AtomicI32::new(self.generation()),
        };
        self.insert(url, item);
    }

    /// Port of `Get`.
    pub fn get(&self, url: &str) -> ReleaseCacheItem {
        let item = self.lock().get(url).cloned();
        match item {
            Some(item) => ReleaseCacheItem {
                item: Some(item),
                cache_generation: self.generation(),
            },
            None => ReleaseCacheItem::default(),
        }
    }

    /// Port of `Clear`.
    pub fn clear(&self) {
        let removed: Vec<_> = self.lock().drain().map(|(_, item)| item).collect();
        for item in removed {
            self.total_size.fetch_sub(item.size(), Ordering::Relaxed);
        }
    }

    fn insert(&self, url: &str, item: HttpCacheItem) {
        if self.disabled {
            return;
        }
        let old = self.lock().insert(url.to_owned(), Arc::new(item));
        if let Some(old) = old {
            self.total_size.fetch_sub(old.size(), Ordering::Relaxed);
        }
    }

    /// Port of `FreeSpace`: drops about half of the cached bytes, oldest confirmations first
    /// in the sense C# uses (anything not confirmed in the last minute once half is freed).
    pub(crate) fn free_space(&self) {
        if self.is_free_space_running.swap(true, Ordering::AcqRel) {
            return;
        }
        let size_to_clear = self.total_size.load(Ordering::Relaxed) / 2;
        let start = Instant::now();
        let mut size_cleared = 0u64;
        let mut items = self.lock();
        items.retain(|_, item| {
            let last_server_update = item.last_server_update();
            if last_server_update > start {
                return true;
            }
            if size_cleared > size_to_clear
                && start.duration_since(last_server_update) <= Duration::from_secs(60)
            {
                return true;
            }
            size_cleared += item.size();
            false
        });
        drop(items);
        self.total_size.fetch_sub(
            size_cleared.min(self.total_size.load(Ordering::Relaxed)),
            Ordering::Relaxed,
        );
        self.is_free_space_running.store(false, Ordering::Release);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<HttpCacheItem>>> {
        self.items
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_replays_items() {
        let cache = HttpCache::new(1024);
        assert!(cache.get("/a").change_vector().is_none());
        assert_eq!(cache.get("/a").age(), Duration::MAX);
        cache.set("/a", "A:1", Bytes::from_static(b"{}"));
        let item = cache.get("/a");
        assert_eq!(item.change_vector(), Some("A:1"));
        assert_eq!(item.payload().unwrap().as_ref(), b"{}");
        assert!(!item.might_have_been_modified());
        cache.increment_generation();
        assert!(!item.might_have_been_modified());
        let item = cache.get("/a");
        assert!(item.might_have_been_modified());
        item.not_modified();
        assert!(!cache.get("/a").might_have_been_modified());
        assert_eq!(cache.number_of_items(), 1);
        cache.clear();
        assert_eq!(cache.number_of_items(), 0);
    }

    #[test]
    fn caches_not_found_responses() {
        let cache = HttpCache::new(1024);
        cache.set_not_found("/missing", true);
        let item = cache.get("/missing");
        assert_eq!(item.change_vector(), Some(NOT_FOUND_RESPONSE));
        assert!(item.payload().is_none());
        assert!(item.item().unwrap().flags().not_found);
        assert!(item.item().unwrap().flags().aggressively_cached);
    }

    #[test]
    fn frees_space_when_over_the_limit() {
        let cache = HttpCache::new(10);
        cache.set("/a", "1", Bytes::from_static(b"12345678"));
        cache.set("/b", "2", Bytes::from_static(b"12345678"));
        assert!(cache.number_of_items() < 2);
    }
}
