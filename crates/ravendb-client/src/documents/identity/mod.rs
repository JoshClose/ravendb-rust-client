//! Port of `Raven.Client.Documents.Identity`: HiLo document id generation
//! (`AsyncHiLoIdGenerator`, `AsyncMultiDatabaseHiLoIdGenerator`,
//! `AsyncMultiTypeHiLoIdGenerator`, `HiLoIdGenerator`, `NextHiLoCommand`,
//! `HiLoReturnCommand`).
//!
//! Not ported yet: the identity work (agent b) fills this module. The store's `close()`
//! has a hook for returning unused HiLo ranges.
