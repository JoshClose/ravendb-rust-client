//! Port of `Raven.Client.Documents.Operations.ETL.Snowflake`: ETL to Snowflake.

mod configuration;
mod connection_string;

pub use configuration::{SnowflakeEtlConfiguration, SnowflakeEtlTable};
pub use connection_string::SnowflakeConnectionString;
