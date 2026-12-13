//! Ports of `Raven.Client/Documents/AI/ContentPart.cs` (`ContentPart` and `TextPart`) and
//! `AiMessagePromptTypes.cs` (the internal `AiMessagePromptFields` and `AiMessagePromptTypes`).

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

/// Port of the internal `AiMessagePromptFields`: the property names of a prompt part. C#'s
/// `Image` (`"image"`) is declared but not used by the client, so it is left out.
pub(crate) mod prompt_fields {
    /// `Text`.
    pub(crate) const TEXT: &str = "text";
    /// `Type`.
    pub(crate) const TYPE: &str = "type";
}

/// Port of the internal `AiMessagePromptTypes`: the values of a prompt part's `type`.
pub(crate) mod prompt_types {
    /// `Text`.
    pub(crate) const TEXT: &str = "text";
}

/// Port of `ContentPart`: one part of the user prompt of a conversation turn.
///
/// C# has an abstract class with one subclass, `TextPart`; the parts the server accepts are
/// the variants here. A part serializes as C#'s `ToJson` writes it, with lowercase names:
///
/// ```
/// use ravendb_client::documents::ai::ContentPart;
///
/// let part = ContentPart::text("What is the capital of France?");
/// assert_eq!(part.part_type(), "text");
/// assert_eq!(
///     serde_json::to_string(&part).unwrap(),
///     r#"{"type":"text","text":"What is the capital of France?"}"#
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContentPart {
    /// Port of `TextPart`: text.
    Text(TextPart),
}

impl ContentPart {
    /// A text part (C#'s `new TextPart(text)`).
    pub fn text(text: impl Into<String>) -> Self {
        ContentPart::Text(TextPart::new(text))
    }

    /// Port of `Type`: the part's type identifier, `"text"` for text.
    pub fn part_type(&self) -> &'static str {
        match self {
            ContentPart::Text(_) => prompt_types::TEXT,
        }
    }
}

impl From<TextPart> for ContentPart {
    fn from(part: TextPart) -> Self {
        ContentPart::Text(part)
    }
}

impl From<String> for ContentPart {
    /// A text part.
    fn from(text: String) -> Self {
        ContentPart::text(text)
    }
}

impl From<&str> for ContentPart {
    /// A text part.
    fn from(text: &str) -> Self {
        ContentPart::text(text)
    }
}

impl Serialize for ContentPart {
    /// Port of `ToJson`: `{"type": …, "text": …}`.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ContentPart::Text(part) => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry(prompt_fields::TYPE, self.part_type())?;
                map.serialize_entry(prompt_fields::TEXT, &part.text)?;
                map.end()
            }
        }
    }
}

/// Port of `TextPart`: a text part of the user prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextPart {
    /// Port of `Text`.
    pub text: String,
}

impl TextPart {
    /// Port of `TextPart(text)`.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_parts_serialize_as_csharp_to_json() {
        // TextPart.ToJson: [AiMessagePromptFields.Type] = Type, [AiMessagePromptFields.Text] = Text.
        let parts: Vec<ContentPart> = vec![
            "first".into(),
            String::from("second").into(),
            TextPart::new("with \"quotes\"\nand a line break").into(),
        ];
        assert_eq!(
            serde_json::to_string(&parts).unwrap(),
            r#"[{"type":"text","text":"first"},{"type":"text","text":"second"},{"type":"text","text":"with \"quotes\"\nand a line break"}]"#
        );
        assert!(parts.iter().all(|p| p.part_type() == "text"));
    }

    #[test]
    fn an_empty_text_part_is_still_sent() {
        assert_eq!(
            serde_json::to_string(&ContentPart::Text(TextPart::default())).unwrap(),
            r#"{"type":"text","text":""}"#
        );
    }
}
