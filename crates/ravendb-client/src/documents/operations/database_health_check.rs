//! Port of `Raven.Client/Documents/Operations/DatabaseHealthCheckOperation.cs`, the
//! command the request executor sends to failed nodes until they answer again.
//!
//! Not ported yet: the request-executor work (agent a) fills this file. For servers that
//! don't support it, C# falls back to `GetStatisticsOperation` with the `failure=check`
//! debug tag; that operation belongs to the operations work (agent c).
