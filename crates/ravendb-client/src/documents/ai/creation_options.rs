//! Port of `Raven.Client/Documents/AI/AiConversationCreationOptions.cs`
//! (`AiConversationCreationOptions`, `AiConversationParameterOptions` and
//! `AiConversationParameter`).

use crate::exceptions::{Error, Result};
use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Port of `AiConversationCreationOptions`: the parameters a conversation passes to its agent
/// (the agent's queries and actions read them), and when the conversation expires.
///
/// It is sent with every turn; the server uses it when the turn creates the conversation.
///
/// ```
/// use ravendb_client::documents::ai::{AiConversationCreationOptions, AiConversationParameterOptions};
///
/// let options = AiConversationCreationOptions::new()
///     .add_parameter("company", "companies/90-A")?
///     .add_parameter_with_options("ssn", "123-45-6789", AiConversationParameterOptions::new().send_to_model(false))?
///     .expiration_in_sec(3600);
/// assert_eq!(
///     serde_json::to_string(&options).unwrap(),
///     r#"{"ExpirationInSec":3600,"MaxModelIterationsPerCall":null,"Parameters":{"company":{"Value":"companies/90-A","SendToModel":true},"ssn":{"Value":"123-45-6789","SendToModel":false}}}"#
/// );
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiConversationCreationOptions {
    /// Port of `ExpirationInSec`: when set, the server may delete the conversation document
    /// this many seconds after its last change.
    pub expiration_in_sec: Option<i32>,
    /// Port of `MaxModelIterationsPerCall`: how many times the model may call tools in one
    /// turn before it must answer (the agent's own limit when `None`).
    pub max_model_iterations_per_call: Option<i32>,
    /// Port of `Parameters`: the conversation's parameters by name, in the order they were
    /// added. `None` sends `null`.
    pub parameters: Option<IndexMap<String, AiConversationParameter>>,
}

impl AiConversationCreationOptions {
    /// Port of `AiConversationCreationOptions()`: no parameters, no expiration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `AiConversationCreationOptions(Dictionary<string, AiConversationParameter>)`.
    pub fn with_parameters(
        parameters: impl IntoIterator<Item = (impl Into<String>, AiConversationParameter)>,
    ) -> Self {
        Self {
            parameters: Some(
                parameters
                    .into_iter()
                    .map(|(name, parameter)| (name.into(), parameter))
                    .collect(),
            ),
            ..Self::default()
        }
    }

    /// Port of `AiConversationCreationOptions(Dictionary<string, object>)`: each value becomes
    /// a parameter sent to the model.
    pub fn with_values(
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<Value>)>,
    ) -> Self {
        Self::with_parameters(
            values
                .into_iter()
                .map(|(name, value)| (name, AiConversationParameter::new(value))),
        )
    }

    /// Port of `AddParameter(name, value)`: adds a parameter that is sent to the model. Any
    /// JSON value works (strings, numbers, booleans, arrays as C# sends collections, objects
    /// with `serde_json::json!`). Fails, as C#'s dictionary throws, when a parameter with
    /// that name was already added.
    pub fn add_parameter(self, name: impl Into<String>, value: impl Into<Value>) -> Result<Self> {
        self.add_parameter_with_options(name, value, AiConversationParameterOptions::new())
    }

    /// Port of `AddParameter(name, value, options)`: adds a parameter with the given options
    /// (for example, one the model must not see). Fails when a parameter with that name was
    /// already added.
    pub fn add_parameter_with_options(
        mut self,
        name: impl Into<String>,
        value: impl Into<Value>,
        options: AiConversationParameterOptions,
    ) -> Result<Self> {
        let parameters = self.parameters.get_or_insert_with(IndexMap::new);
        match parameters.entry(name.into()) {
            Entry::Occupied(entry) => Err(Error::invalid_argument(format!(
                "An item with the same key has already been added. Key: {}",
                entry.key()
            ))),
            Entry::Vacant(entry) => {
                entry.insert(AiConversationParameter {
                    value: value.into(),
                    send_to_model: options.send_to_model,
                });
                Ok(self)
            }
        }
    }

    /// Sets [`expiration_in_sec`](Self::expiration_in_sec).
    #[must_use]
    pub fn expiration_in_sec(mut self, seconds: i32) -> Self {
        self.expiration_in_sec = Some(seconds);
        self
    }

    /// Sets [`max_model_iterations_per_call`](Self::max_model_iterations_per_call).
    #[must_use]
    pub fn max_model_iterations_per_call(mut self, iterations: i32) -> Self {
        self.max_model_iterations_per_call = Some(iterations);
        self
    }
}

/// Port of `AiConversationParameterOptions`: how a parameter added with
/// [`AiConversationCreationOptions::add_parameter_with_options`] is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AiConversationParameterOptions {
    /// Port of `SendToModel` (default `true`): whether the model sees the parameter. It does
    /// only when this is `true` and the agent's configuration allows it too. When `false`,
    /// the agent's queries, actions and sub-agents still get it.
    pub send_to_model: bool,
}

impl Default for AiConversationParameterOptions {
    fn default() -> Self {
        Self {
            send_to_model: true,
        }
    }
}

impl AiConversationParameterOptions {
    /// The defaults: the parameter is sent to the model.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`send_to_model`](Self::send_to_model).
    #[must_use]
    pub fn send_to_model(mut self, send_to_model: bool) -> Self {
        self.send_to_model = send_to_model;
        self
    }
}

/// Port of `AiConversationParameter`: a parameter's value and whether the model sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiConversationParameter {
    /// Port of `Value`.
    #[serde(default)]
    pub value: Value,
    /// Port of `SendToModel` (default `true`): the model sees the parameter only when this is
    /// `true` and the agent's configuration allows it too.
    #[serde(default = "default_true")]
    pub send_to_model: bool,
}

fn default_true() -> bool {
    true
}

impl AiConversationParameter {
    /// A parameter sent to the model.
    pub fn new(value: impl Into<Value>) -> Self {
        Self {
            value: value.into(),
            send_to_model: true,
        }
    }

    /// Sets [`send_to_model`](Self::send_to_model).
    #[must_use]
    pub fn send_to_model(mut self, send_to_model: bool) -> Self {
        self.send_to_model = send_to_model;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_serialize_every_property_as_csharp_to_json() {
        // C#'s ToJson writes the three properties, null when not set.
        assert_eq!(
            serde_json::to_string(&AiConversationCreationOptions::new()).unwrap(),
            r#"{"ExpirationInSec":null,"MaxModelIterationsPerCall":null,"Parameters":null}"#
        );
    }

    // Port of the Java client's
    // AiConversationOptionsSerializationTest.parametersSerializeWithValueAndSendToModel.
    #[test]
    fn parameters_serialize_with_value_and_send_to_model() {
        let options = AiConversationCreationOptions::new()
            .add_parameter("company", "companies/90-A")
            .unwrap()
            .add_parameter_with_options(
                "ssn",
                "123-45-6789",
                AiConversationParameterOptions::new().send_to_model(false),
            )
            .unwrap()
            .max_model_iterations_per_call(7)
            .expiration_in_sec(60);

        let json = serde_json::to_value(&options).unwrap();
        assert_eq!(json["Parameters"]["company"]["Value"], "companies/90-A");
        assert_eq!(json["Parameters"]["company"]["SendToModel"], true);
        assert_eq!(json["Parameters"]["ssn"]["Value"], "123-45-6789");
        assert_eq!(json["Parameters"]["ssn"]["SendToModel"], false);
        assert_eq!(json["MaxModelIterationsPerCall"], 7);
        assert_eq!(json["ExpirationInSec"], 60);
    }

    #[test]
    fn values_of_any_json_type_keep_their_order() {
        let options = AiConversationCreationOptions::new()
            .add_parameter("z-last-name-first", "x")
            .unwrap()
            .add_parameter("tags", vec!["a", "b"])
            .unwrap()
            .add_parameter("age", 30)
            .unwrap()
            .add_parameter("active", true)
            .unwrap()
            .add_parameter("handle", json!({"Handle": "abc123"}))
            .unwrap();
        assert_eq!(
            serde_json::to_string(options.parameters.as_ref().unwrap()).unwrap(),
            r#"{"z-last-name-first":{"Value":"x","SendToModel":true},"tags":{"Value":["a","b"],"SendToModel":true},"age":{"Value":30,"SendToModel":true},"active":{"Value":true,"SendToModel":true},"handle":{"Value":{"Handle":"abc123"},"SendToModel":true}}"#
        );
    }

    #[test]
    fn adding_a_parameter_twice_fails() {
        let error = AiConversationCreationOptions::new()
            .add_parameter("company", "companies/1-A")
            .unwrap()
            .add_parameter("company", "companies/2-A")
            .unwrap_err();
        assert!(
            matches!(&error, Error::InvalidArgument { message } if message.contains("Key: company")),
            "{error:?}"
        );
    }

    #[test]
    fn constructors_wrap_values_as_parameters_sent_to_the_model() {
        let from_values = AiConversationCreationOptions::with_values([("a", 1), ("b", 2)]);
        let from_parameters = AiConversationCreationOptions::with_parameters([
            ("a", AiConversationParameter::new(1)),
            ("b", AiConversationParameter::new(2).send_to_model(true)),
        ]);
        assert_eq!(from_values, from_parameters);
        assert_eq!(
            AiConversationCreationOptions::with_values(Vec::<(String, Value)>::new()).parameters,
            Some(IndexMap::new())
        );
    }

    #[test]
    fn reads_back_what_it_writes() {
        let options = AiConversationCreationOptions::new()
            .add_parameter("company", "companies/90-A")
            .unwrap()
            .expiration_in_sec(10);
        let json = serde_json::to_string(&options).unwrap();
        assert_eq!(
            serde_json::from_str::<AiConversationCreationOptions>(&json).unwrap(),
            options
        );
        // SendToModel defaults to true when missing.
        let parameter: AiConversationParameter = serde_json::from_str(r#"{"Value":5}"#).unwrap();
        assert!(parameter.send_to_model);
    }
}
