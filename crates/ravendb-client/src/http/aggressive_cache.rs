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
