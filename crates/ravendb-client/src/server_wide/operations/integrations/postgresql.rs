//! Port of `Raven.Client.ServerWide.Operations.Integrations.PostgreSQL`:
//! `PostgreSqlConfiguration.cs`, `PostgreSqlAuthenticationConfiguration.cs` and
//! `PostgreSqlUser.cs`.

use serde::{Deserialize, Serialize};

/// Port of `PostgreSqlConfiguration`: lets PostgreSQL clients query the database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PostgreSqlConfiguration {
    /// Port of `Authentication`: the users PostgreSQL clients sign in as.
    #[serde(default)]
    pub authentication: Option<PostgreSqlAuthenticationConfiguration>,
}

impl PostgreSqlConfiguration {
    /// A configuration with the given users.
    pub fn new<I: IntoIterator<Item = PostgreSqlUser>>(users: I) -> Self {
        Self {
            authentication: Some(PostgreSqlAuthenticationConfiguration {
                users: users.into_iter().collect(),
            }),
        }
    }
}

/// Port of `PostgreSqlAuthenticationConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PostgreSqlAuthenticationConfiguration {
    /// Port of `Users`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub users: Vec<PostgreSqlUser>,
}

/// Port of `PostgreSqlUser`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PostgreSqlUser {
    /// Port of `Username`.
    #[serde(default)]
    pub username: Option<String>,
    /// Port of `Password`.
    #[serde(default)]
    pub password: Option<String>,
}

impl PostgreSqlUser {
    /// A user with a name and password.
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: Some(username.into()),
            password: Some(password.into()),
        }
    }
}

/// Keeps the password out of debug output.
impl std::fmt::Debug for PostgreSqlUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgreSqlUser")
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let configuration = PostgreSqlConfiguration::new([PostgreSqlUser::new("user", "pass")]);
        let json = serde_json::to_string(&configuration).unwrap();
        assert_eq!(
            json,
            r#"{"Authentication":{"Users":[{"Username":"user","Password":"pass"}]}}"#
        );
        assert_eq!(
            serde_json::from_str::<PostgreSqlConfiguration>(&json).unwrap(),
            configuration
        );
        assert!(!format!("{configuration:?}").contains("\"pass\""));
    }
}
