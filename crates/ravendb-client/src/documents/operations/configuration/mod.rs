//! Port of `Raven.Client.Documents.Operations.Configuration`: the client configuration a
//! database administrator stores on the server (which the request executor applies over the
//! conventions, `RequestExecutor.UpdateClientConfigurationAsync`) and the Studio
//! configuration.
//!
//! | C# | Rust |
//! |---|---|
//! | `ClientConfiguration` | [`ClientConfiguration`] |
//! | `GetClientConfigurationOperation`, its `Result` and command | [`GetClientConfigurationOperation`], [`GetClientConfigurationResult`], [`GetClientConfigurationCommand`] |
//! | `PutClientConfigurationOperation` | [`PutClientConfigurationOperation`], [`PutClientConfigurationCommand`] |
//! | `StudioConfiguration`, `StudioEnvironment` | [`StudioConfiguration`], [`StudioEnvironment`] |
//! | `GetStudioConfigurationOperation` (internal) | crate-private |

mod client_configuration;
mod get_client_configuration;
mod get_studio_configuration;
mod put_client_configuration;
mod studio_configuration;

pub use client_configuration::ClientConfiguration;
pub use get_client_configuration::{
    GetClientConfigurationCommand, GetClientConfigurationOperation, GetClientConfigurationResult,
};
pub use put_client_configuration::{
    PutClientConfigurationCommand, PutClientConfigurationOperation,
};
pub use studio_configuration::{StudioConfiguration, StudioEnvironment};
