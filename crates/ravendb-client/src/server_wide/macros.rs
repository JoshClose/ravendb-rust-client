//! `server_enum!`: the shape of every enum the server sends in the `server_wide` module.

/// Declares a server enum: the C# names, plus `Unknown(String)` for names this client version
/// doesn't know. The first variant is the default, as the zero value is in C#. Serialized as
/// the C# name (Newtonsoft's `StringEnumConverter`, as the client and server use).
macro_rules! server_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(#[$first_meta:meta])* $first:ident,
            $( $(#[$vmeta:meta])* $variant:ident ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Default, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(from = "String", into = "String")]
        #[non_exhaustive]
        pub enum $name {
            $(#[$first_meta])*
            #[default]
            $first,
            $( $(#[$vmeta])* $variant, )*
            /// A value this client version doesn't know.
            Unknown(String),
        }

        impl $name {
            /// The C# name.
            pub fn as_str(&self) -> &str {
                match self {
                    Self::$first => stringify!($first),
                    $( Self::$variant => stringify!($variant), )*
                    Self::Unknown(value) => value,
                }
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                match value.as_str() {
                    stringify!($first) => Self::$first,
                    $( stringify!($variant) => Self::$variant, )*
                    _ => Self::Unknown(value),
                }
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::from(value.to_owned())
            }
        }

        impl From<$name> for String {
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
