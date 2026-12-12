//! Port of `Raven.Client/Http/AggressiveCacheMode.cs` and the `AggressiveCacheOptions` class
//! (`Raven.Client/Http/AggressiveCacheOptions.cs`).

use std::time::Duration;

/// Whether aggressively cached responses are invalidated through the Changes API.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AggressiveCacheMode {
    /// `TrackChanges`: a change notification marks cached responses as possibly stale.
    #[default]
    TrackChanges,
    /// `DoNotTrackChanges`: cached responses are used until they expire.
    DoNotTrackChanges,
}

/// How long and how responses are cached aggressively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AggressiveCacheOptions {
    /// How long a cached response is used without asking the server.
    pub duration: Duration,
    /// Whether changes invalidate cached responses.
    pub mode: AggressiveCacheMode,
}

impl AggressiveCacheOptions {
    /// Options with the given duration and mode.
    pub fn new(duration: Duration, mode: AggressiveCacheMode) -> Self {
        Self { duration, mode }
    }
}

tokio::task_local! {
    /// The aggressive-caching scopes the current future runs in, innermost last: the
    /// executor's key and its options (`None` disables aggressive caching). C# keeps one
    /// `AsyncLocal<AggressiveCacheOptions>` per executor (ADR-0009).
    static SCOPES: Vec<(usize, Option<AggressiveCacheOptions>)>;
}

/// The options of the innermost scope for the executor with this key: `None` outside any
/// scope for it, `Some(None)` inside a scope that disables aggressive caching.
pub(crate) fn scoped_options(executor: usize) -> Option<Option<AggressiveCacheOptions>> {
    SCOPES
        .try_with(|scopes| {
            scopes
                .iter()
                .rev()
                .find(|(key, _)| *key == executor)
                .map(|(_, options)| *options)
        })
        .ok()
        .flatten()
}

/// Runs `future` with these options for the executor with this key (nested inside the
/// scopes already active).
pub(crate) async fn in_scope<F: Future>(
    executor: usize,
    options: Option<AggressiveCacheOptions>,
    future: F,
) -> F::Output {
    let mut scopes = SCOPES.try_with(Clone::clone).unwrap_or_default();
    scopes.push((executor, options));
    SCOPES.scope(scopes, future).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scopes_nest_per_executor() {
        let options = AggressiveCacheOptions::new(
            Duration::from_secs(5),
            AggressiveCacheMode::DoNotTrackChanges,
        );
        assert_eq!(scoped_options(1), None);
        in_scope(1, Some(options), async {
            assert_eq!(scoped_options(1), Some(Some(options)));
            assert_eq!(scoped_options(2), None);
            in_scope(1, None, async {
                assert_eq!(scoped_options(1), Some(None));
            })
            .await;
            assert_eq!(scoped_options(1), Some(Some(options)));
        })
        .await;
        assert_eq!(scoped_options(1), None);
    }
}
