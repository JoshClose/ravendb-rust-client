//! Port of `Raven.Client/Documents/Operations/Identities/SeedIdentityForOperation.cs`.

use super::validate_name;
use crate::documents::commands::SeedIdentityForCommand;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;

/// Sets an identity's value and returns the value it has afterwards. Without `force_update`
/// the server only raises it.
#[derive(Debug, Clone)]
pub struct SeedIdentityForOperation {
    identity_name: String,
    identity_value: i64,
    force_update: bool,
}

impl SeedIdentityForOperation {
    /// Port of `SeedIdentityForOperation(name, value, forceUpdate)`.
    pub fn new(name: impl Into<String>, value: i64, force_update: bool) -> Result<Self> {
        let identity_name = name.into();
        validate_name(&identity_name)?;
        Ok(Self {
            identity_name,
            identity_value: value,
            force_update,
        })
    }
}

impl MaintenanceOperation for SeedIdentityForOperation {
    type Command = SeedIdentityForCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<SeedIdentityForCommand> {
        Ok(SeedIdentityForCommand::new(
            self.identity_name.clone(),
            self.identity_value,
            self.force_update,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_the_name() {
        assert!(SeedIdentityForOperation::new("", 1, false).is_err());
        assert!(SeedIdentityForOperation::new("users", 1, true).is_ok());
    }
}
