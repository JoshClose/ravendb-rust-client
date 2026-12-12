//! Port of `Raven.Client/Documents/Operations/Identities/NextIdentityForOperation.cs`.

use super::validate_name;
use crate::documents::commands::NextIdentityForCommand;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;

/// Increments an identity and returns its new value.
#[derive(Debug, Clone)]
pub struct NextIdentityForOperation {
    identity_name: String,
}

impl NextIdentityForOperation {
    /// Port of `NextIdentityForOperation(name)`: `name` is the identity, such as `users`.
    pub fn new(name: impl Into<String>) -> Result<Self> {
        let identity_name = name.into();
        validate_name(&identity_name)?;
        Ok(Self { identity_name })
    }
}

impl MaintenanceOperation for NextIdentityForOperation {
    type Command = NextIdentityForCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<NextIdentityForCommand> {
        Ok(NextIdentityForCommand::new(self.identity_name.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_the_name() {
        assert!(NextIdentityForOperation::new(" ").is_err());
        assert!(NextIdentityForOperation::new("users").is_ok());
    }
}
