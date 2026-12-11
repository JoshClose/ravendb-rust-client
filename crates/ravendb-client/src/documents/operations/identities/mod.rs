//! Port of `Raven.Client.Documents.Operations.Identities`.

mod get_identities;
mod next_identity_for;
mod seed_identity_for;

pub use get_identities::{GetIdentitiesCommand, GetIdentitiesOperation};
pub use next_identity_for::NextIdentityForOperation;
pub use seed_identity_for::SeedIdentityForOperation;

use crate::exceptions::{Error, Result};

/// The name check of both operations (C# throws `ArgumentNullException`).
fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(Error::invalid_argument(
            "The field name cannot be null or whitespace.",
        ));
    }
    Ok(())
}
