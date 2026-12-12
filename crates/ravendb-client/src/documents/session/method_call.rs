//! Ports of `MethodCall.cs` and `CmpXchg.cs`: server-side method calls used as the value of
//! a `where` condition.

use serde_json::Value;

/// Port of `MethodCall`: a server-side method whose result a `where` condition compares
/// against. The only one is [`CmpXchg`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum MethodCall {
    /// `cmpxchg(key)`: the value of a compare-exchange entry.
    CmpXchg(CmpXchg),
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
