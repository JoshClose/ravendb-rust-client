//! Declarative helpers for DTO modules: server enums and `Debug` output that hides secrets.
//!
//! Import them by path: `use crate::util::macros::{server_enum, debug_with_secrets};`. Every
//! module of the crate declares its server enums with this one `server_enum!`.

use std::collections::HashMap;
use std::fmt;

/// Declares a server enum (porting guide §4): the C# names, serialized as strings, plus
/// `Unknown(String)` for names this client version doesn't know. The first variant is the
/// `Default` (C#'s `default(T)`, the enum's zero value). A variant whose wire name differs
/// from its Rust name gives it after `=`:
///
/// ```ignore
/// server_enum! {
///     /// Port of `OngoingTaskType`.
///     pub enum OngoingTaskType {
///         /// `Replication`.
///         Replication,
///         /// `RavenEtl`.
///         RavenEtl = "RavenEtl",
///     }
/// }
/// ```
macro_rules! server_enum {
    (@wire $variant:ident) => { stringify!($variant) };
    (@wire $variant:ident $wire:literal) => { $wire };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(#[$first_meta:meta])* $first:ident $(= $first_wire:literal)?
            $(, $(#[$vmeta:meta])* $variant:ident $(= $wire:literal)? )* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(from = "String", into = "String")]
        #[non_exhaustive]
        $vis enum $name {
            $(#[$first_meta])*
            $first,
            $( $(#[$vmeta])* $variant, )*
            /// A value this client version doesn't know.
            Unknown(String),
        }

        impl $name {
            /// The name the server uses (C#'s `ToString()`).
            pub fn as_str(&self) -> &str {
                match self {
                    Self::$first => $crate::util::macros::server_enum!(@wire $first $($first_wire)?),
                    $( Self::$variant => $crate::util::macros::server_enum!(@wire $variant $($wire)?), )*
                    Self::Unknown(value) => value,
                }
            }
        }

        impl ::std::default::Default for $name {
            fn default() -> Self {
                Self::$first
            }
        }

        impl ::std::convert::From<String> for $name {
            fn from(value: String) -> Self {
                match value.as_str() {
                    $crate::util::macros::server_enum!(@wire $first $($first_wire)?) => Self::$first,
                    $( $crate::util::macros::server_enum!(@wire $variant $($wire)?) => Self::$variant, )*
                    _ => Self::Unknown(value),
                }
            }
        }

        impl ::std::convert::From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::from(value.to_owned())
            }
        }

        impl ::std::convert::From<$name> for String {
            fn from(value: $name) -> Self {
                value.as_str().to_owned()
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

/// Implements `Debug` for a struct with secret fields (passwords, keys, tokens, connection
/// strings): the secrets print as `"***"` when set. Every field must be listed, either before
/// `secrets` or after it, or the impl doesn't compile:
///
/// ```ignore
/// debug_with_secrets!(FtpSettings { url, user_name, disabled } secrets { password });
/// ```
macro_rules! debug_with_secrets {
    ($name:ident { $($field:ident),* $(,)? } secrets { $($secret:ident),* $(,)? }) => {
        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                let Self { $($field,)* $($secret,)* } = self;
                f.debug_struct(stringify!($name))
                    $(.field(stringify!($field), $field))*
                    $(.field(stringify!($secret), &$crate::util::macros::Redacted($secret)))*
                    .finish()
            }
        }
    };
}

pub(crate) use debug_with_secrets;
pub(crate) use server_enum;

/// A secret field in `Debug` output: `"***"` when set, so the value never appears in logs.
pub(crate) struct Redacted<'a, T: ?Sized>(pub(crate) &'a T);

/// Values [`Redacted`] can hide.
pub(crate) trait Secret {
    fn fmt_redacted(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result;
}

impl Secret for String {
    fn fmt_redacted(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("\"\"")
        } else {
            f.write_str("\"***\"")
        }
    }
}

impl<T: Secret> Secret for Option<T> {
    fn fmt_redacted(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            None => f.write_str("None"),
            Some(value) => {
                f.write_str("Some(")?;
                value.fmt_redacted(f)?;
                f.write_str(")")
            }
        }
    }
}

impl<T: Secret> Secret for Box<T> {
    fn fmt_redacted(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt_redacted(f)
    }
}

/// Maps of options (for example Kafka's `ConnectionOptions`): keys print, values don't.
impl Secret for HashMap<String, String> {
    fn fmt_redacted(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut keys: Vec<&String> = self.keys().collect();
        keys.sort();
        f.debug_map()
            .entries(keys.into_iter().map(|key| (key, RedactedValue)))
            .finish()
    }
}

struct RedactedValue;

impl fmt::Debug for RedactedValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"***\"")
    }
}

impl<T: Secret + ?Sized> fmt::Debug for Redacted<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt_redacted(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    server_enum! {
        /// A test enum.
        pub enum Color {
            /// `Red`.
            Red,
            /// `DarkBlue`, sent as `dark-blue`.
            DarkBlue = "dark-blue",
            /// `Green`.
            Green,
        }
    }

    #[derive(Default)]
    struct Credentials {
        user: String,
        password: String,
        token: Option<String>,
        options: HashMap<String, String>,
    }

    debug_with_secrets!(Credentials { user } secrets { password, token, options });

    #[test]
    fn server_enums_round_trip() {
        assert_eq!(Color::default(), Color::Red);
        assert_eq!(
            serde_json::to_string(&Color::DarkBlue).unwrap(),
            "\"dark-blue\""
        );
        assert_eq!(
            serde_json::from_str::<Color>("\"Green\"").unwrap(),
            Color::Green
        );
        assert_eq!(
            serde_json::from_str::<Color>("\"Purple\"").unwrap(),
            Color::Unknown("Purple".into())
        );
        assert_eq!(Color::Unknown("Purple".into()).to_string(), "Purple");
        assert_eq!(Color::from("dark-blue"), Color::DarkBlue);
        assert_eq!(Color::from("DarkBlue"), Color::Unknown("DarkBlue".into()));
    }

    #[test]
    fn secrets_do_not_show_in_debug_output() {
        let mut credentials = Credentials {
            user: "admin".into(),
            password: "hunter2".into(),
            token: Some("t0k3n".into()),
            ..Credentials::default()
        };
        credentials
            .options
            .insert("sasl.password".into(), "s3cret".into());
        let debug = format!("{credentials:?}");
        assert!(debug.contains("admin"), "{debug}");
        assert!(debug.contains("sasl.password"), "{debug}");
        for secret in ["hunter2", "t0k3n", "s3cret"] {
            assert!(!debug.contains(secret), "{debug}");
        }
        assert_eq!(
            format!("{:?}", Credentials::default()),
            r#"Credentials { user: "", password: "", token: None, options: {} }"#
        );
    }
}
