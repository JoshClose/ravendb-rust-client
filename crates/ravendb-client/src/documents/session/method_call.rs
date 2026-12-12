//! Ports of `MethodCall.cs`, `CmpXchg.cs` and `Queries/RavenDocumentQuery.cs` (RavenDB 7.2):
//! server-side method calls used as the value of a `where` condition.
//!
//! C#'s `RavenDocumentQuery.Now()`, `Now(offset)`, `Today()` and `CmpXchg(key)` are
//! [`MethodCall::now`], [`MethodCall::now_with_offset`], [`MethodCall::today`] and
//! [`MethodCall::cmp_xchg`].

use serde_json::Value;

/// Port of `MethodCall`: a server-side method whose result a `where` condition compares
/// against.
///
/// ```
/// use ravendb_client::documents::session::MethodCall;
///
/// // where ExpiresAt < now($p0), with $p0 = "+30d"
/// let in_a_month = MethodCall::now_with_offset("+30d");
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum MethodCall {
    /// `cmpxchg(key)`: the value of a compare-exchange entry.
    CmpXchg(CmpXchg),
    /// `now()` or `now($offset)` (RavenDB 7.2): the server's current time, moved by the
    /// offset (such as `+30d` or `-1h`) when there is one. Port of `RavenDocumentQuery.Time`.
    Now {
        /// The offset from the current time.
        offset: Option<String>,
    },
    /// `today()` (RavenDB 7.2): the server's current date. Port of `RavenDocumentQuery.Time`.
    Today,
}

impl MethodCall {
    /// Port of `RavenDocumentQuery.Now()`: `now()`.
    pub fn now() -> Self {
        MethodCall::Now { offset: None }
    }

    /// Port of `RavenDocumentQuery.Now(offset)`: `now($p)`, the current time moved by
    /// `offset` (such as `+30d` or `-1h`).
    pub fn now_with_offset(offset: impl Into<String>) -> Self {
        MethodCall::Now {
            offset: Some(offset.into()),
        }
    }

    /// Port of `RavenDocumentQuery.Today()`: `today()`.
    pub fn today() -> Self {
        MethodCall::Today
    }

    /// Port of `RavenDocumentQuery.CmpXchg(key)`: the value of the compare-exchange entry
    /// `key` (as [`CmpXchg::value`], which C# 7.2 marks obsolete in favor of this).
    pub fn cmp_xchg(key: impl Into<String>) -> Self {
        MethodCall::CmpXchg(CmpXchg::value(key))
    }
}

/// Port of `CmpXchg`: the value of the compare-exchange entry `key`, as the value of a
/// `where` condition (`where Name = cmpxchg($p0)`).
///
/// ```
/// use ravendb_client::documents::session::CmpXchg;
///
/// let value = CmpXchg::value("users/emails/john");
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CmpXchg {
    /// Port of `Args`.
    pub args: Vec<Value>,
    /// Port of `AccessPath`: a property of the value (`cmpxchg($p0).Name`).
    pub access_path: Option<String>,
}

impl CmpXchg {
    /// Port of `CmpXchg.Value(key)`.
    pub fn value(key: impl Into<String>) -> Self {
        Self {
            args: vec![Value::String(key.into())],
            access_path: None,
        }
    }

    /// Compares against the property `path` of the value.
    #[must_use]
    pub fn access_path(mut self, path: impl Into<String>) -> Self {
        self.access_path = Some(path.into());
        self
    }
}

impl From<CmpXchg> for MethodCall {
    fn from(value: CmpXchg) -> Self {
        MethodCall::CmpXchg(value)
    }
}
