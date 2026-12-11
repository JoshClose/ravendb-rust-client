//! Port of `Raven.Client.Documents.Identity`: HiLo document id generation
//! (`AsyncHiLoIdGenerator`, `AsyncMultiDatabaseHiLoIdGenerator`,
//! `AsyncMultiTypeHiLoIdGenerator`, `HiLoIdGenerator`, `GenerateEntityIdOnTheClient`,
//! `HiLoResult`). `NextHiLoCommand` and `HiLoReturnCommand` go in
//! `documents/commands/next_hilo.rs` and `documents/commands/hilo_return.rs`, which belong
//! to the same work.
//!
//! Not ported yet: the identity work (agent b) fills this module. The store's `close()`
//! has a hook for returning unused HiLo ranges.
