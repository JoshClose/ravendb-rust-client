//! Port of `Raven.Client/ServerWide/Commands/PutSecretKeyCommand.cs`.

use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use bytes::Bytes;
use std::fmt;

/// Stores the encryption key of a database on a node (`POST /admin/secrets?name=…`), before
/// creating an encrypted database. Needs a secured server.
#[derive(Clone)]
pub struct PutSecretKeyCommand {
    name: String,
    base64_key: String,
    overwrite: bool,
}

impl fmt::Debug for PutSecretKeyCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PutSecretKeyCommand")
            .field("name", &self.name)
            .field("overwrite", &self.overwrite)
            .finish_non_exhaustive()
    }
}

impl PutSecretKeyCommand {
    /// Port of `PutSecretKeyCommand(name, base64Key)`: the key of database `name`, base64
    /// encoded (256 bits).
    pub fn new(name: impl Into<String>, base64_key: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            base64_key: base64_key.into(),
            overwrite: false,
        }
    }

    /// Port of the `overwrite` argument: replace an existing key. Data encrypted with the old
    /// key can't be read after that.
    #[must_use]
    pub fn overwrite(mut self, overwrite: bool) -> Self {
        self.overwrite = overwrite;
        self
    }
}

impl RavenCommand for PutSecretKeyCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/admin/secrets?name={}", node.url, self.name);
        if self.overwrite {
            url.push_str("&overwrite=True");
        }
        // C# sends a StringContent.
        let mut request = RavenRequest::post(url)
            .with_body(RequestBody::Bytes(Bytes::from(self.base64_key.clone())));
        request.add_header("Content-Type", "text/plain; charset=utf-8")?;
        Ok(request)
    }

    fn into_result(self) {}
}
