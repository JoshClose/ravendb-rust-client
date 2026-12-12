//! The session's cache of time-series ranges: the static `AddToCache`, `MergeRanges` and
//! `UpdateExistingRange` of `InMemoryDocumentSessionOperations.cs`, and the cache parts of
//! `AsyncSessionDocumentTimeSeries.cs` (`NotInCache`, `ServeFromCache`,
//! `MergeRangesWithResults`, `ChopRelevantRange`, `SkipAndTrimRangeIfNeeded`).
//!
//! The ranges of one time series are kept sorted by `from` and don't overlap. Everything here
//! is a pure function of the ranges, so the merge rules are unit-tested without a server.
//!
//! Two deliberate differences from C#, both following the Node.js client:
//! - When merging, the first entry of a range is skipped only if it repeats the last entry
//!   already merged (`_duplicatesToSkip`); C# always skips it, which drops an entry when a
//!   cached range ends between two entries.
//! - When a new range starts after `fromRange` and ends inside `toRange`, C# updates
//!   `ranges[toRangeIndex]` after removing the ranges in between, which is then the wrong
//!   range (or out of bounds); this port updates `toRange` at its new position.

use crate::documents::operations::time_series::{
    TimeSeriesEntry, TimeSeriesRange, TimeSeriesRangeResult,
};
use chrono::{DateTime, Utc};

/// A range of the cache.
pub(crate) fn range(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    entries: Vec<TimeSeriesEntry>,
) -> TimeSeriesRangeResult {
    TimeSeriesRangeResult {
        from,
        to,
        entries,
        total_results: None,
        includes: None,
        hash: None,
    }
}

/// Port of `NotInCache`: no cached range of the series overlaps `[from, to]`.
pub(crate) fn not_in_cache(
    ranges: Option<&Vec<TimeSeriesRangeResult>>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> bool {
    let Some(ranges) = ranges else {
        return true;
    };
    let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
        return true;
    };
    // C# compares with nullable dates: a comparison with null is false.
    to.is_some_and(|to| first.from > to) || from.is_some_and(|from| last.to < from)
}

/// Port of the private `AddToCache(cache, newRange, name)`: adds a range the server returned
/// (an include) to the cached ranges of its series.
pub(crate) fn add_range(ranges: &mut Vec<TimeSeriesRangeResult>, new_range: TimeSeriesRangeResult) {
    let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
        // no local ranges in cache for this series
        ranges.push(new_range);
        return;
    };
    if first.from > new_range.to || last.to < new_range.from {
        // the entire range [from, to] is out of cache bounds
        let index = if first.from > new_range.to {
            0
        } else {
            ranges.len()
        };
        ranges.insert(index, new_range);
        return;
    }

    let mut from_index = None;
    let mut to_index = 0;
    let mut already_in_cache = false;
    while to_index < ranges.len() {
        if ranges[to_index].from <= new_range.from {
            if ranges[to_index].to >= new_range.to {
                already_in_cache = true;
                break;
            }
            from_index = Some(to_index);
            to_index += 1;
            continue;
        }
        if ranges[to_index].to >= new_range.to {
            break;
        }
        to_index += 1;
    }

    if already_in_cache {
        update_existing_range(&mut ranges[to_index], &new_range);
        return;
    }
    let merged = merge_ranges(from_index, to_index, ranges, &new_range);
    add_merged(
        new_range.from,
        new_range.to,
        from_index,
        to_index,
        ranges,
        merged,
    );
}

/// Port of the internal `AddToCache(timeseries, from, to, fromRangeIndex, toRangeIndex,
/// ranges, cache, values)`: replaces the cached ranges between `from_index` (the last range
/// starting at or before `from`, if any) and `to_index` (the first range ending at or after
/// `to`, or `ranges.len()`) with one range `[from, to]` holding `values`.
pub(crate) fn add_merged(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    from_index: Option<usize>,
    to_index: usize,
    ranges: &mut Vec<TimeSeriesRangeResult>,
    values: Vec<TimeSeriesEntry>,
) {
    let Some(from_index) = from_index else {
        // didn't find a 'fromRange' => all ranges in cache start after 'from'
        if to_index == ranges.len() {
            // the requested range [from, to] contains all the ranges that are in cache
            // e.g. [[2,3], [4,5], [7,10]] + [1,15] => [[1,15]]
            *ranges = vec![range(from, to, values)];
            return;
        }
        if ranges[to_index].from > to {
            // requested range ends before 'toRange' starts
            // e.g. [[2,3], [4,5], [7,10]] + [1,6] => [[1,6], [7,10]]
            ranges.drain(..to_index);
            ranges.insert(0, range(from, to, values));
            return;
        }
        // the requested range ends inside 'toRange'
        // e.g. [[2,3], [4,5], [7,10]] + [1,8] => [[1,10]]
        ranges[to_index].from = from;
        ranges[to_index].entries = values;
        ranges.drain(..to_index);
        return;
    };

    if to_index == ranges.len() {
        // didn't find a 'toRange' => all the ranges in cache end before 'to'
        if ranges[from_index].to < from {
            // requested range starts after 'fromRange' ends
            // e.g. [[2,3], [5,6], [7,10]] + [4,12] => [[2,3], [4,12]]
            ranges.truncate(from_index + 1);
            ranges.push(range(from, to, values));
            return;
        }
        // the requested range starts inside 'fromRange'
        // e.g. [[2,3], [4,6], [7,10]] + [5,12] => [[2,3], [4,12]]
        ranges[from_index].to = to;
        ranges[from_index].entries = values;
        ranges.truncate(from_index + 1);
        return;
    }

    // found both 'fromRange' and 'toRange'
    if ranges[from_index].to < from {
        // requested range starts after 'fromRange' ends
        if ranges[to_index].from > to {
            // requested range ends before 'toRange' starts
            // e.g. [[2,3], [5,6], [7,8], [10,12]] + [4,9] => [[2,3], [4,9], [10,12]]
            ranges.drain(from_index + 1..to_index);
            ranges.insert(from_index + 1, range(from, to, values));
            return;
        }
        // requested range ends inside 'toRange'
        // e.g. [[2,3], [5,6], [7,10]] + [4,9] => [[2,3], [4,10]]
        ranges.drain(from_index + 1..to_index);
        let to_range = &mut ranges[from_index + 1];
        to_range.from = from;
        to_range.entries = values;
        return;
    }

    // the requested range starts inside 'fromRange'
    if ranges[to_index].from > to {
        // requested range ends before 'toRange' starts
        // e.g. [[2,4], [5,6], [8,10]] + [3,7] => [[2,7], [8,10]]
        ranges[from_index].to = to;
        ranges[from_index].entries = values;
        ranges.drain(from_index + 1..to_index);
        return;
    }
    // the requested range starts inside 'fromRange' and ends inside 'toRange'
    // e.g. [[2,4], [5,6], [8,10]] + [3,9] => [[2,10]]
    ranges[from_index].to = ranges[to_index].to;
    ranges[from_index].entries = values;
    ranges.drain(from_index + 1..=to_index);
}

/// Port of `MergeRanges`: the entries of `fromRange` before the new range, the new range's
/// entries, and the entries of `toRange` after it.
fn merge_ranges(
    from_index: Option<usize>,
    to_index: usize,
    ranges: &[TimeSeriesRangeResult],
    new_range: &TimeSeriesRangeResult,
) -> Vec<TimeSeriesEntry> {
    let mut merged = Vec::new();
    if let Some(from_index) = from_index
        && ranges[from_index].to >= new_range.from
    {
        merged.extend(
            ranges[from_index]
                .entries
                .iter()
                .take_while(|entry| entry.timestamp < new_range.from)
                .cloned(),
        );
    }
    merged.extend(new_range.entries.iter().cloned());
    if to_index < ranges.len() && ranges[to_index].from <= new_range.to {
        merged.extend(
            ranges[to_index]
                .entries
                .iter()
                .filter(|entry| entry.timestamp > new_range.to)
                .cloned(),
        );
    }
    merged
}

/// Port of `UpdateExistingRange`: replaces the entries of a cached range that the new range
/// (which it contains) covers.
fn update_existing_range(local: &mut TimeSeriesRangeResult, new_range: &TimeSeriesRangeResult) {
    let index = local
        .entries
        .iter()
        .position(|entry| entry.timestamp >= new_range.from)
        .unwrap_or(local.entries.len());
    let mut values: Vec<TimeSeriesEntry> = local.entries[..index].to_vec();
    values.extend(new_range.entries.iter().cloned());
    values.extend(
        local.entries[index..]
            .iter()
            .filter(|entry| entry.timestamp > new_range.to)
            .cloned(),
    );
    local.entries = values;
}

/// What `ServeFromCache` found in the cache for `[from, to]`.
#[derive(Debug)]
pub(crate) enum CacheLookup {
    /// One cached range holds every entry asked for (already chopped to the page).
    Hit(Vec<TimeSeriesEntry>),
    /// Parts are missing: get `missing` from the server, then merge with
    /// [`merge_ranges_with_results`].
    Partial {
        /// The last range starting at or before `from`.
        from_index: Option<usize>,
        /// The first range ending at or after `to`, or the number of ranges.
        to_index: usize,
        /// The gaps to read from the server.
        missing: Vec<TimeSeriesRange>,
    },
}

/// The first half of `ServeFromCache`: a cached range that contains `[from, to]` (or holds a
/// full page), or the gaps between the cached ranges to get from the server. `ranges` isn't
/// empty.
pub(crate) fn lookup(
    name: &str,
    ranges: &[TimeSeriesRangeResult],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    start: i32,
    page_size: i32,
) -> CacheLookup {
    let gap = |from: DateTime<Utc>, to: DateTime<Utc>| {
        let mut range = TimeSeriesRange::new(name);
        range.from = Some(from);
        range.to = Some(to);
        range
    };
    let mut from_index = None;
    let mut missing = Vec::new();
    let mut to_index = 0;
    while to_index < ranges.len() {
        let current = &ranges[to_index];
        if current.from <= from {
            let cached = i64::try_from(current.entries.len()).unwrap_or(i64::MAX);
            if current.to >= to || cached - i64::from(start) >= i64::from(page_size) {
                // the whole range, or a full page of it, is in the cache
                return CacheLookup::Hit(chop_relevant_range(current, from, to, start, page_size));
            }
            from_index = Some(to_index);
            to_index += 1;
            continue;
        }
        // the missing part between the previous range's end (or 'from') and this range's
        // start (or 'to')
        let gap_from = if to_index == 0 || ranges[to_index - 1].to < from {
            from
        } else {
            ranges[to_index - 1].to
        };
        let gap_to = if current.from <= to { current.from } else { to };
        missing.push(gap(gap_from, gap_to));
        if current.to >= to {
            break;
        }
        to_index += 1;
    }
    if to_index == ranges.len()
        && let Some(last) = ranges.last()
    {
        // [from, to] ends after every cached range
        missing.push(gap(last.to, to));
    }
    CacheLookup::Partial {
        from_index,
        to_index,
        missing,
    }
}

/// Node.js's `_duplicatesToSkip`: 1 if `entries` starts with the entry `merged` ends with.
fn duplicates_to_skip(merged: &[TimeSeriesEntry], entries: &[TimeSeriesEntry]) -> usize {
    match (merged.last(), entries.first()) {
        (Some(last), Some(first)) if last.timestamp == first.timestamp => 1,
        _ => 0,
    }
}

/// Port of `MergeRangesWithResults`: the cached ranges from `from_index` to `to_index` merged
/// with the ranges the server returned for the gaps. Returns the merged entries (for the
/// cache) and the entries within `[from, to]` (for the caller).
pub(crate) fn merge_ranges_with_results(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    ranges: &[TimeSeriesRangeResult],
    from_index: Option<usize>,
    to_index: usize,
    from_server: &[TimeSeriesRangeResult],
) -> (Vec<TimeSeriesEntry>, Vec<TimeSeriesEntry>) {
    let mut skip = 0;
    let mut trim = 0;
    let mut current = 0;
    let mut merged: Vec<TimeSeriesEntry> = Vec::new();
    fn add(merged: &mut Vec<TimeSeriesEntry>, entries: &[TimeSeriesEntry]) {
        let skip = duplicates_to_skip(merged, entries);
        merged.extend(entries[skip..].iter().cloned());
    }

    // C#: from 'fromRange' (or the first range) to 'toRange' (or the last range), inclusive
    let start = from_index.unwrap_or(0);
    let end = to_index.saturating_add(1).min(ranges.len());
    for (i, range) in ranges.iter().enumerate().take(end).skip(start) {
        if Some(i) == from_index {
            if range.from <= from && from <= range.to {
                // [from, to] starts inside 'fromRange': skip [fromRange.from, from] when
                // returning the result
                for entry in &range.entries {
                    merged.push(entry.clone());
                    if entry.timestamp < from {
                        skip += 1;
                    }
                }
            }
            continue;
        }

        if current < from_server.len() && from_server[current].from < range.from {
            add(&mut merged, &from_server[current].entries);
            current += 1;
        }

        if i == to_index {
            if range.from <= to {
                // [from, to] ends inside 'toRange': trim [to, toRange.to] when returning the
                // result
                let first = duplicates_to_skip(&merged, &range.entries);
                for entry in &range.entries[first..] {
                    merged.push(entry.clone());
                    if entry.timestamp > to {
                        trim += 1;
                    }
                }
            }
            continue;
        }

        add(&mut merged, &range.entries);
    }

    if current < from_server.len() {
        // [from, to] ends after every cached range: the last part is from the server
        add(&mut merged, &from_server[current].entries);
    }

    let result = skip_and_trim_range_if_needed(
        from,
        to,
        from_index.map(|index| &ranges[index]),
        ranges.get(to_index),
        &merged,
        skip,
        trim,
    );
    (merged, result)
}

/// Port of `SkipAndTrimRangeIfNeeded`.
fn skip_and_trim_range_if_needed(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    from_range: Option<&TimeSeriesRangeResult>,
    to_range: Option<&TimeSeriesRangeResult>,
    values: &[TimeSeriesEntry],
    skip: usize,
    trim: usize,
) -> Vec<TimeSeriesEntry> {
    let skip_first = from_range.is_some_and(|range| range.to >= from);
    let trim_last = to_range.is_some_and(|range| range.from <= to);
    let skip = if skip_first { skip } else { 0 };
    let trim = if trim_last { trim } else { 0 };
    let take = values.len().saturating_sub(skip).saturating_sub(trim);
    values.iter().skip(skip).take(take).cloned().collect()
}

/// Port of `ChopRelevantRange`: the entries of a range within `[from, to]`, skipping `start`
/// and taking at most `page_size`.
fn chop_relevant_range(
    range: &TimeSeriesRangeResult,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    start: i32,
    page_size: i32,
) -> Vec<TimeSeriesEntry> {
    let mut start = start;
    let mut page_size = page_size;
    let mut result = Vec::new();
    for entry in &range.entries {
        if entry.timestamp > to {
            break;
        }
        if entry.timestamp < from {
            continue;
        }
        if start > 0 {
            start -= 1;
            continue;
        }
        if page_size <= 0 {
            break;
        }
        page_size -= 1;
        result.push(entry.clone());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// Day `n` of a month: the tests write ranges as `[2,3]` like the C# comments.
    fn day(n: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 1, n, 0, 0, 0).unwrap()
    }

    fn entries(days: &[u32]) -> Vec<TimeSeriesEntry> {
        days.iter()
            .map(|&d| TimeSeriesEntry::new(day(d), [f64::from(d)]))
            .collect()
    }

    /// A range `[from, to]` with an entry on each of its days.
    fn r(from: u32, to: u32) -> TimeSeriesRangeResult {
        range(
            day(from),
            day(to),
            entries(&(from..=to).collect::<Vec<_>>()),
        )
    }

    fn bounds(ranges: &[TimeSeriesRangeResult]) -> Vec<(u32, u32)> {
        use chrono::Datelike;
        ranges
            .iter()
            .map(|range| (range.from.day(), range.to.day()))
            .collect()
    }

    fn days_of(entries: &[TimeSeriesEntry]) -> Vec<u32> {
        use chrono::Datelike;
        entries.iter().map(|entry| entry.timestamp.day()).collect()
    }

    #[test]
    fn not_in_cache_checks_the_bounds() {
        let ranges = vec![r(2, 3), r(5, 6)];
        assert!(not_in_cache(None, None, None));
        assert!(not_in_cache(Some(&Vec::new()), None, None));
        assert!(!not_in_cache(Some(&ranges), None, None));
        assert!(not_in_cache(Some(&ranges), None, Some(day(1))));
        assert!(not_in_cache(Some(&ranges), Some(day(7)), None));
        assert!(!not_in_cache(Some(&ranges), Some(day(4)), Some(day(4))));
    }

    #[test]
    fn add_range_inserts_out_of_bounds_ranges() {
        let mut ranges = Vec::new();
        add_range(&mut ranges, r(5, 6));
        add_range(&mut ranges, r(2, 3));
        add_range(&mut ranges, r(8, 9));
        assert_eq!(bounds(&ranges), [(2, 3), (5, 6), (8, 9)]);
    }

    #[test]
    fn add_range_updates_a_range_that_contains_it() {
        let mut ranges = vec![r(2, 8)];
        let mut new_range = range(day(4), day(5), entries(&[4]));
        new_range.entries[0].values = vec![40.0];
        add_range(&mut ranges, new_range);
        assert_eq!(bounds(&ranges), [(2, 8)]);
        // day 5 is gone: the new range says it has no entry
        assert_eq!(days_of(&ranges[0].entries), [2, 3, 4, 6, 7, 8]);
        assert_eq!(ranges[0].entries[2].values, [40.0]);
    }

    #[test]
    fn add_range_merges_overlapping_ranges() {
        // the C# comments' examples
        type Bounds = &'static [(u32, u32)];
        let cases: [(Bounds, (u32, u32), Bounds); 8] = [
            (&[(2, 3), (4, 5), (7, 10)], (1, 15), &[(1, 15)]),
            (&[(2, 3), (4, 5), (7, 10)], (1, 6), &[(1, 6), (7, 10)]),
            (&[(2, 3), (4, 5), (7, 10)], (1, 8), &[(1, 10)]),
            (&[(2, 3), (5, 6), (7, 10)], (4, 12), &[(2, 3), (4, 12)]),
            (&[(2, 3), (4, 6), (7, 10)], (5, 12), &[(2, 3), (4, 12)]),
            (
                &[(2, 3), (5, 6), (7, 8), (10, 12)],
                (4, 9),
                &[(2, 3), (4, 9), (10, 12)],
            ),
            (&[(2, 4), (5, 6), (8, 10)], (3, 7), &[(2, 7), (8, 10)]),
            (&[(2, 4), (5, 6), (8, 10)], (3, 9), &[(2, 10)]),
        ];
        for (cached, (from, to), expected) in cases {
            let mut ranges: Vec<_> = cached.iter().map(|&(f, t)| r(f, t)).collect();
            add_range(&mut ranges, r(from, to));
            assert_eq!(bounds(&ranges), expected, "{cached:?} + [{from},{to}]");
            // every day of a merged range has its entry once, in order
            use chrono::Datelike;
            for range in &ranges {
                let days = days_of(&range.entries);
                let all: Vec<u32> = (range.from.day()..=range.to.day()).collect();
                assert_eq!(days, all, "{cached:?} + [{from},{to}]");
            }
        }
    }

    #[test]
    fn add_range_moves_to_range_after_removing_the_ones_in_between() {
        // C# indexes the list with the old 'toRangeIndex' here and fails.
        let mut ranges = vec![r(2, 3), r(5, 6), r(7, 10)];
        add_merged(
            day(4),
            day(9),
            Some(0),
            2,
            &mut ranges,
            entries(&[4, 5, 6, 7, 8, 9, 10]),
        );
        assert_eq!(bounds(&ranges), [(2, 3), (4, 10)]);
        assert_eq!(days_of(&ranges[1].entries), [4, 5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn lookup_serves_a_containing_range() {
        let ranges = vec![r(2, 10)];
        let CacheLookup::Hit(hit) = lookup("HR", &ranges, day(3), day(6), 1, 2) else {
            panic!("expected a hit");
        };
        assert_eq!(days_of(&hit), [4, 5]);
    }

    #[test]
    fn lookup_serves_a_full_page() {
        let ranges = vec![r(2, 5)];
        let CacheLookup::Hit(hit) = lookup("HR", &ranges, day(2), day(20), 0, 3) else {
            panic!("expected a hit");
        };
        assert_eq!(days_of(&hit), [2, 3, 4]);
    }

    #[test]
    fn lookup_lists_the_gaps() {
        let ranges = vec![r(2, 3), r(5, 6), r(8, 9)];
        let CacheLookup::Partial {
            from_index,
            to_index,
            missing,
        } = lookup("HR", &ranges, day(1), day(12), 0, i32::MAX)
        else {
            panic!("expected gaps");
        };
        assert_eq!(from_index, None);
        assert_eq!(to_index, 3);
        let gaps: Vec<_> = missing
            .iter()
            .map(|range| (range.from.unwrap(), range.to.unwrap()))
            .collect();
        assert_eq!(
            gaps,
            [
                (day(1), day(2)),
                (day(3), day(5)),
                (day(6), day(8)),
                (day(9), day(12))
            ]
        );
    }

    #[test]
    fn merging_with_server_results_fills_the_gaps() {
        let ranges = vec![r(2, 3), r(5, 6), r(8, 9)];
        let from_server = vec![r(1, 2), r(3, 5), r(6, 8), r(9, 12)];
        let (merged, result) =
            merge_ranges_with_results(day(1), day(12), &ranges, None, 3, &from_server);
        assert_eq!(days_of(&merged), (1..=12).collect::<Vec<_>>());
        assert_eq!(days_of(&result), (1..=12).collect::<Vec<_>>());

        let mut cached = ranges;
        add_merged(day(1), day(12), None, 3, &mut cached, merged);
        assert_eq!(bounds(&cached), [(1, 12)]);
    }

    #[test]
    fn merging_skips_and_trims_outside_the_request() {
        // [3,8] starts inside [2,4] and ends inside [7,9]
        let ranges = vec![r(2, 4), r(7, 9)];
        let CacheLookup::Partial {
            from_index,
            to_index,
            missing,
        } = lookup("HR", &ranges, day(3), day(8), 0, i32::MAX)
        else {
            panic!("expected gaps");
        };
        assert_eq!((from_index, to_index), (Some(0), 1));
        assert_eq!(missing.len(), 1);
        let from_server = vec![r(4, 7)];
        let (merged, result) =
            merge_ranges_with_results(day(3), day(8), &ranges, from_index, to_index, &from_server);
        assert_eq!(days_of(&merged), (2..=9).collect::<Vec<_>>());
        assert_eq!(days_of(&result), (3..=8).collect::<Vec<_>>());
    }

    #[test]
    fn merging_keeps_the_first_entry_when_a_range_ends_between_entries() {
        // the cached range ends at noon of day 3, after its last entry: the server's first
        // entry (day 4) is new and must not be dropped (C# drops it).
        let mut cached = r(2, 3);
        cached.to = day(3) + chrono::Duration::hours(12);
        let ranges = vec![cached];
        let from_server = vec![range(ranges[0].to, day(6), entries(&[4, 5, 6]))];
        let (merged, _) =
            merge_ranges_with_results(day(2), day(6), &ranges, Some(0), 1, &from_server);
        assert_eq!(days_of(&merged), [2, 3, 4, 5, 6]);
    }
}
