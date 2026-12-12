//! Port of `Raven.Client/Documents/Attachments/RemoteAttachmentFlags.cs`.

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

/// Port of `RemoteAttachmentFlags`: where an attachment's content lives. C# declares it as
/// `[Flags]` with a single flag and writes it by name; the server writes it as a number in
/// some responses (the remote parameters of a put attachment's result), so both are read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(into = "String")]
#[non_exhaustive]
pub enum RemoteAttachmentFlags {
    /// `None`: the content is stored in the database.
    #[default]
    None,
    /// `Remote`: the content has been uploaded to remote storage.
    Remote,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl RemoteAttachmentFlags {
    /// The wire name.
    pub fn as_str(&self) -> &str {
        match self {
            RemoteAttachmentFlags::None => "None",
            RemoteAttachmentFlags::Remote => "Remote",
            RemoteAttachmentFlags::Unknown(value) => value,
        }
    }
}

impl From<String> for RemoteAttachmentFlags {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => RemoteAttachmentFlags::None,
            "Remote" => RemoteAttachmentFlags::Remote,
            _ => RemoteAttachmentFlags::Unknown(value),
        }
    }
}

impl From<u64> for RemoteAttachmentFlags {
    fn from(value: u64) -> Self {
        match value {
            0 => RemoteAttachmentFlags::None,
            1 => RemoteAttachmentFlags::Remote,
            _ => RemoteAttachmentFlags::Unknown(value.to_string()),
        }
    }
}

impl<'de> Deserialize<'de> for RemoteAttachmentFlags {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Number(u64),
            Name(String),
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Number(value) => value.into(),
            Wire::Name(value) => value.into(),
        })
    }
}

impl From<RemoteAttachmentFlags> for String {
    fn from(value: RemoteAttachmentFlags) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for RemoteAttachmentFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_its_wire_names() {
        for flags in [RemoteAttachmentFlags::None, RemoteAttachmentFlags::Remote] {
            let json = serde_json::to_string(&flags).unwrap();
            assert_eq!(json, format!("\"{flags}\""));
            assert_eq!(
                serde_json::from_str::<RemoteAttachmentFlags>(&json).unwrap(),
                flags
            );
        }
        assert_eq!(
            RemoteAttachmentFlags::from("Remote, Other".to_owned()),
            RemoteAttachmentFlags::Unknown("Remote, Other".to_owned())
        );
        assert_eq!(
            RemoteAttachmentFlags::default(),
            RemoteAttachmentFlags::None
        );
    }

    // RavenDB 7.2.11 writes the flags of a put attachment's remote parameters as a number.
    #[test]
    fn reads_the_numeric_form() {
        for (json, flags) in [
            ("0", RemoteAttachmentFlags::None),
            ("1", RemoteAttachmentFlags::Remote),
            ("4", RemoteAttachmentFlags::Unknown("4".to_owned())),
        ] {
            assert_eq!(
                serde_json::from_str::<RemoteAttachmentFlags>(json).unwrap(),
                flags
            );
        }
    }
}
