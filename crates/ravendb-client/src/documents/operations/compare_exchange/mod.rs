//! Port of `Raven.Client.Documents.Operations.CompareExchange`: cluster-wide key/value
//! entries with optimistic concurrency on an index.
//!
//! | C# | Rust |
//! |---|---|
//! | `CompareExchangeValue<T>` | [`CompareExchangeValue`] |
//! | `CompareExchangeResult<T>` | [`CompareExchangeResult`] |
//! | `PutCompareExchangeValueOperation<T>` | [`PutCompareExchangeValueOperation`] ([`PutCompareExchangeValueCommand`]) |
//! | `GetCompareExchangeValueOperation<T>` | [`GetCompareExchangeValueOperation`] ([`GetCompareExchangeValueCommand`]) |
//! | `GetCompareExchangeValuesOperation<T>` | [`GetCompareExchangeValuesOperation`] ([`GetCompareExchangeValuesCommand`]) |
//! | `DeleteCompareExchangeValueOperation<T>` | [`DeleteCompareExchangeValueOperation`] ([`DeleteCompareExchangeValueCommand`]) |
//! | `CompareExchangeValueResultParser<T>`, `CompareExchangeValueBlittableJsonConverter` | internal: values are read and written with serde |
//!
//! Values are any `T` serde can write and read. The metadata is a JSON object
//! (`serde_json::Map`); C#'s `materializeMetadata` switch has no counterpart.

mod delete;
#[cfg(test)]
mod fixture_tests;
mod get;
mod get_values;
mod put;
mod value;

pub use delete::{DeleteCompareExchangeValueCommand, DeleteCompareExchangeValueOperation};
pub use get::{GetCompareExchangeValueCommand, GetCompareExchangeValueOperation};
pub use get_values::{GetCompareExchangeValuesCommand, GetCompareExchangeValuesOperation};
pub use put::{PutCompareExchangeValueCommand, PutCompareExchangeValueOperation};
pub use value::{CompareExchangeResult, CompareExchangeValue};
#[allow(unused_imports)] // For the session (cluster transactions, lazy loads).
pub(crate) use value::{
    deserialize_object, get_single_value, get_value, get_values, validate_metadata_for_put,
};
