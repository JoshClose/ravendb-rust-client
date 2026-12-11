//! Port of `Raven.Client.Util`: helpers shared by every area of the client.
//!
//! - `url_encoding`: the .NET URL encoders (`WebUtility.UrlEncode`, `Uri.EscapeDataString`)
//!   that commands use to build query strings.
//! - `raft_id_generator`: `Util/RaftIdGenerator.cs`.
//! - `resource_name_validator`: `Util/ResourceNameValidator.cs`.

mod raft_id_generator;
mod resource_name_validator;
mod url_encoding;

pub use raft_id_generator::RaftIdGenerator;
pub use resource_name_validator::ResourceNameValidator;
pub use url_encoding::{escape_data_string, unescape_data_string, url_encode};
