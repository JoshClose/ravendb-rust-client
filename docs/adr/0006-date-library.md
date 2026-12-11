# ADR-0006: Date and time library

- **Status:** Accepted (recommended option, 2026-12-11)
- **Date:** 2026-12-11
- **Related:** PLAN.md §4.3, §4.4, §4.5 item 6

## Context

RavenDB stores dates as strings in .NET's round-trip format (`"o"`), with seven fractional
digits:

- `DateTime` with kind UTC: `2026-12-11T10:15:30.1234567Z`
- `DateTime` with kind Unspecified: `2026-12-11T10:15:30.1234567` (no offset)
- `DateTimeOffset`: `2026-12-11T10:15:30.1234567+02:00`

Metadata such as `@last-modified` uses the same format. Range queries and sorting compare
these strings, so the client must always write all seven digits, or documents written by Rust
and .NET sort differently. `TimeSpan` is written as `[-][d.]hh:mm:ss[.fffffff]` and can be
negative.

The date type appears in the public API (document fields, time series timestamps, query
parameters), so the choice is hard to change after the first stable release.

## Options

### Option 1: chrono (recommended)

`DateTime<Utc>` for UTC, `NaiveDateTime` for Unspecified, `DateTime<FixedOffset>` for
`DateTimeOffset`. The most widely used date crate; serde support is mature, and it maps onto
the three .NET kinds directly. Its 0.4 series has been stable for years.

### Option 2: time

Comparable coverage (`OffsetDateTime`, `PrimitiveDateTime`), smaller. Formatting goes through
format descriptions. Less common in the database-client ecosystem.

### Option 3: jiff

A newer design with time zones built in (`Timestamp`, `civil::DateTime`, `Zoned`). A clean
API, but a smaller user base for now.

## Decision

chrono for the public API, with serde helpers in the crate (for example
`ravendb_client::serde::date_time`) that read any number of fractional digits and always
write seven. `TimeSpan` maps to `std::time::Duration`, with its own serde helper.

## Consequences

- chrono is a public dependency; a chrono major release would be a breaking change for us.
- Users of `time` or `jiff` convert at the edges. Optional features with serde helpers for
  those crates can be added later without breaking anything.

## Validation

- Unit tests: round trips of all three .NET forms, values with fewer than seven digits, and
  `TimeSpan` forms with days and fractions.
- An integration test that stores dates written by the server (`@last-modified`) and by the
  client, then sorts and range-queries them.

## Open questions

- Negative `TimeSpan` values can't be a `Duration`. Use `chrono::TimeDelta` where upstream
  allows negative values, or reject them?
- Whether `NaiveDateTime` (Unspecified kind) should be accepted in query parameters, given how
  easily it hides time-zone bugs.
