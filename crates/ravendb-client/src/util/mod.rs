//! Port of `Raven.Client.Util`: helpers shared by every area of the client.
//!
//! - `url_encoding`: the .NET URL encoders (`WebUtility.UrlEncode`, `Uri.EscapeDataString`)
//!   that commands use to build query strings.
//! - `raft_id_generator`: `Util/RaftIdGenerator.cs`.
//! - `resource_name_validator`: `Util/ResourceNameValidator.cs`.
//! - `size`: `Util/Size.cs`.
//! - `time_value`: `Sparrow/TimeValue.cs`, the durations of time-series policies.
//! - `client_change_vector_utils`: `Sparrow/Utils/ClientChangeVectorUtils.cs`.
//! - `macros`: `server_enum!` and `debug_with_secrets!` for DTO modules (not a C# port).

pub(crate) mod client_change_vector_utils;
pub(crate) mod macros;
mod raft_id_generator;
mod resource_name_validator;
mod size;
pub(crate) mod tcp_json_stream;
pub(crate) mod tcp_utils;
mod time_value;
mod url_encoding;

pub use raft_id_generator::RaftIdGenerator;
pub use resource_name_validator::ResourceNameValidator;
pub use size::Size;
pub use time_value::{TimeValue, TimeValueUnit};
pub use url_encoding::{escape_data_string, unescape_data_string, url_encode};
