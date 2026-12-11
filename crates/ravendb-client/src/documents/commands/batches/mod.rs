//! Port of `Raven.Client.Documents.Commands.Batches`. Phase 1 has [`PutResult`]; the
//! raw-commands work (agent c) adds `BatchCommand`, the `ICommandData` types and
//! `BatchOptions`.

mod put_result;

pub use put_result::PutResult;
