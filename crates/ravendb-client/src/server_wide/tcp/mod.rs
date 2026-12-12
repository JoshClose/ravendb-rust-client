//! Port of `Raven.Client.ServerWide.Tcp`: the header and version negotiation of RavenDB's
//! TCP connections (the subscription workers use them; see ADR-0010).
//!
//! | C# | Rust |
//! |---|---|
//! | `TcpConnectionHeaderMessage` (with `OperationTypes`, `AuthorizationInfo`, `SupportedFeatures`, the version constants and tables) | [`TcpConnectionHeaderMessage`], [`OperationTypes`], [`AuthorizationInfo`], [`SupportedFeatures`], the constants and functions of this module |
//! | `TcpConnectionHeaderResponse`, `TcpConnectionStatus` | [`TcpConnectionHeaderResponse`], [`TcpConnectionStatus`] |
//! | `LicensedFeatures` | [`LicensedFeatures`] |
//! | `TcpNegotiation` (internal) | `negotiation` (crate-private) |

mod connection_header;
mod connection_header_response;
mod licensed_features;
pub(crate) mod negotiation;

pub use connection_header::*;
pub use connection_header_response::{TcpConnectionHeaderResponse, TcpConnectionStatus};
pub use licensed_features::LicensedFeatures;
