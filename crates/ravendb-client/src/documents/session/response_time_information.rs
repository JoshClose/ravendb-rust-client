//! Port of `Raven.Client/Documents/Session/ResponseTimeInformation.cs`.

use std::time::Duration;

/// Port of `ResponseTimeInformation`: how long the server and the client took to run the
/// session's pending lazy operations
/// ([`execute_all_pending_lazy_operations`](super::EagerSessionOperations::execute_all_pending_lazy_operations)).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResponseTimeInformation {
    /// Port of `TotalServerDuration`: the sum of the server's durations.
    pub total_server_duration: Duration,
    /// Port of `TotalClientDuration`: the time from the first request to the last result.
    pub total_client_duration: Duration,
    /// Port of `DurationBreakdown`: the server's duration of each request.
    pub duration_breakdown: Vec<ResponseTimeItem>,
}

impl ResponseTimeInformation {
    /// Port of `ComputeServerTotal`.
    pub(crate) fn compute_server_total(&mut self) {
        self.total_server_duration = self
            .duration_breakdown
            .iter()
            .map(|item| item.duration)
            .sum();
    }
}

/// Port of `ResponseTimeItem`: the server's duration of one request of a multi-get (its
/// `Request-Time` header).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResponseTimeItem {
    /// Port of `Url`: the request's URL and query.
    pub url: String,
    /// Port of `Duration`.
    pub duration: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_the_server_durations() {
        let mut info = ResponseTimeInformation::default();
        info.duration_breakdown.push(ResponseTimeItem {
            url: "/docs?&id=a".to_owned(),
            duration: Duration::from_millis(3),
        });
        info.duration_breakdown.push(ResponseTimeItem {
            url: "/docs?&id=b".to_owned(),
            duration: Duration::from_millis(4),
        });
        info.compute_server_total();
        assert_eq!(info.total_server_duration, Duration::from_millis(7));
    }
}
