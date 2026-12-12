//! Port of `Raven.Client.Documents.Commands.MultiGet`: several GET requests sent in one
//! `POST /multi_get`, the transport of the session's lazy operations.
//!
//! | C# | Rust |
//! |---|---|
//! | `MultiGetCommand` | [`MultiGetCommand`] |
//! | `GetRequest`, `GetRequest.IContent` | [`GetRequest`] (the content is raw JSON) |
//! | `GetResponse` | [`GetResponse`] |

mod get_request;
mod get_response;
mod multi_get_command;

pub use get_request::GetRequest;
pub use get_response::GetResponse;
pub use multi_get_command::MultiGetCommand;
