//! Port of `Raven.Client/Documents/AI/AiOutputOptions.cs`.

use crate::exceptions::{Error, Result};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

/// Port of `AiOutputOptions`: the shape of the answer for one conversation turn, overriding
/// the agent's sample object or output schema for that turn only.
///
/// - [`with_sample_object`](Self::with_sample_object): an example answer; the server derives
///   the JSON schema from it.
/// - [`with_output_schema`](Self::with_output_schema): an explicit JSON schema.
/// - [`no_schema`](Self::no_schema): no structured output; the model answers with free text,
///   which the turn's result reads as a `String`.
///
/// It is sent as C#'s `ToJson` writes it: the sample object as a JSON string, and only the
/// options that are set.
///
/// ```
/// use ravendb_client::documents::ai::AiOutputOptions;
///
/// #[derive(serde::Serialize)]
/// struct Summary {
///     summary: String,
///     score: i32,
/// }
///
/// let options = AiOutputOptions::with_sample_object(&Summary { summary: "short".into(), score: 5 })?;
/// assert_eq!(
///     serde_json::to_string(&options).unwrap(),
///     r#"{"SampleObject":"{\"summary\":\"short\",\"score\":5}"}"#
/// );
/// assert_eq!(serde_json::to_string(&AiOutputOptions::no_schema()).unwrap(), r#"{"NoSchema":true}"#);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AiOutputOptions {
    sample_object: Option<String>,
    output_schema: Option<String>,
    /// Port of `NoSchema`: no structured output; the model answers with free text.
    pub no_schema: bool,
}

impl AiOutputOptions {
    /// Port of `AiOutputOptions()`: no override. Sent as an empty object, which leaves the
    /// agent's own schema in place.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `AiOutputOptions(sampleObject)`: answers shaped like `sample`. The sample is
    /// serialized now (C# serializes it with the conventions when the request is made). Fails,
    /// as C# throws `ArgumentNullException`, when it serializes to `null`.
    pub fn with_sample_object<T: Serialize + ?Sized>(sample: &T) -> Result<Self> {
        let json = serde_json::to_string(sample)
            .map_err(|e| Error::serialization("the sample object", e))?;
        if json == "null" {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'sampleObject')",
            ));
        }
        Ok(Self {
            sample_object: Some(json),
            ..Self::default()
        })
    }

    /// Port of `AiOutputOptions(outputSchema)`: answers that follow the JSON schema `schema`.
    /// Fails, as C# throws, when it is empty or whitespace.
    pub fn with_output_schema(schema: impl Into<String>) -> Result<Self> {
        let schema = schema.into();
        if schema.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'outputSchema')",
            ));
        }
        Ok(Self {
            output_schema: Some(schema),
            ..Self::default()
        })
    }

    /// `new AiOutputOptions { NoSchema = true }`: no structured output for the turn.
    pub fn no_schema() -> Self {
        Self {
            no_schema: true,
            ..Self::default()
        }
    }

    /// Port of `SampleObject`: the sample answer, as the JSON text that is sent.
    pub fn sample_object(&self) -> Option<&str> {
        self.sample_object.as_deref()
    }

    /// Port of `OutputSchema`: the explicit JSON schema. The server prefers it to the sample
    /// object when both are set.
    pub fn output_schema(&self) -> Option<&str> {
        self.output_schema.as_deref()
    }
}

impl Serialize for AiOutputOptions {
    /// Port of `ToJson`: `SampleObject` (a JSON string), `OutputSchema` and `NoSchema`, each
    /// only when set.
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some(sample) = &self.sample_object {
            map.serialize_entry("SampleObject", sample)?;
        }
        if let Some(schema) = &self.output_schema {
            map.serialize_entry("OutputSchema", schema)?;
        }
        if self.no_schema {
            map.serialize_entry("NoSchema", &true)?;
        }
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct AlternativeSchema {
        summary: String,
        score: i32,
    }

    fn json(options: &AiOutputOptions) -> String {
        serde_json::to_string(options).unwrap()
    }

    // Port of the Java client's AiOutputOptionsTest.constructorsValidateArguments (the Java
    // check of a string given as a sample object belongs to the conversation, not here).
    #[test]
    fn constructors_validate_arguments() {
        assert!(matches!(
            AiOutputOptions::with_sample_object(&Option::<String>::None),
            Err(Error::InvalidArgument { .. })
        ));
        for blank in ["", "   "] {
            assert!(matches!(
                AiOutputOptions::with_output_schema(blank),
                Err(Error::InvalidArgument { .. })
            ));
        }
    }

    // Port of the Java client's AiOutputOptionsTest.sampleObjectIsSentAsJsonString and the
    // Node.js client's AiStreamingTest "should send the sample object as a JSON string in
    // OutputOptions".
    #[test]
    fn the_sample_object_is_sent_as_a_json_string() {
        let options = AiOutputOptions::with_sample_object(&AlternativeSchema {
            summary: "a short summary".to_owned(),
            score: 5,
        })
        .unwrap();
        assert_eq!(
            options.sample_object(),
            Some(r#"{"summary":"a short summary","score":5}"#)
        );
        assert_eq!(
            json(&options),
            r#"{"SampleObject":"{\"summary\":\"a short summary\",\"score\":5}"}"#
        );
    }

    // Port of the Java client's AiOutputOptionsTest.outputSchemaIsSent.
    #[test]
    fn the_output_schema_is_sent() {
        let schema = r#"{"name":"alt_output","strict":true}"#;
        let options = AiOutputOptions::with_output_schema(schema).unwrap();
        assert_eq!(options.output_schema(), Some(schema));
        assert_eq!(
            json(&options),
            r#"{"OutputSchema":"{\"name\":\"alt_output\",\"strict\":true}"}"#
        );
    }

    // Port of the Java client's AiOutputOptionsTest.noSchemaIsSent and the Node.js client's
    // AiStreamingTest "should send NoSchema only when true".
    #[test]
    fn no_schema_is_sent_only_when_true() {
        assert_eq!(json(&AiOutputOptions::no_schema()), r#"{"NoSchema":true}"#);
        let mut options = AiOutputOptions::with_output_schema("{}").unwrap();
        options.no_schema = false;
        assert_eq!(json(&options), r#"{"OutputSchema":"{}"}"#);
    }

    #[test]
    fn empty_options_are_an_empty_object() {
        // C# sends `{}` for `new AiOutputOptions()` (the Node.js client leaves it out).
        assert_eq!(json(&AiOutputOptions::new()), "{}");
    }
}
