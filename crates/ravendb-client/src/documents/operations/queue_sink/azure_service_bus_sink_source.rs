//! Port of `Raven.Client/Documents/Operations/QueueSink/AzureServiceBusSinkSource.cs` (7.2).

use super::QueueSinkScript;
use crate::exceptions::{Error, Result};

const SEPARATOR: char = ';';

/// Port of `AzureServiceBusSinkSource`: the entries of [`QueueSinkScript::queues`] for an Azure
/// Service Bus queue sink: `queue` for a queue, `topic;subscription` for a topic
/// subscription (Service Bus names can't contain `;`).
///
/// ```
/// use ravendb_client::documents::operations::queue_sink::AzureServiceBusSinkSource;
///
/// assert_eq!(AzureServiceBusSinkSource::queue("orders").unwrap(), "orders");
/// assert_eq!(
///     AzureServiceBusSinkSource::subscription("events", "ravendb").unwrap(),
///     "events;ravendb"
/// );
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct AzureServiceBusSinkSource;

impl AzureServiceBusSinkSource {
    /// Port of `Queue`: the entry of a queue. Fails, as C# throws, when the name is blank or
    /// contains `;`.
    pub fn queue(queue_name: &str) -> Result<String> {
        if queue_name.trim().is_empty() {
            return Err(argument("Queue name must be non-empty.", "queueName"));
        }
        if queue_name.contains(SEPARATOR) {
            return Err(argument(
                "Queue name must not contain the ';' character.",
                "queueName",
            ));
        }
        Ok(queue_name.to_owned())
    }

    /// Port of `Subscription`: the entry of a topic subscription, `topic;subscription`. Fails,
    /// as C# throws, when a name is blank or contains `;`.
    pub fn subscription(topic_name: &str, subscription_name: &str) -> Result<String> {
        if topic_name.trim().is_empty() {
            return Err(argument("Topic name must be non-empty.", "topicName"));
        }
        if subscription_name.trim().is_empty() {
            return Err(argument(
                "Subscription name must be non-empty.",
                "subscriptionName",
            ));
        }
        if topic_name.contains(SEPARATOR) {
            return Err(argument(
                "Topic name must not contain the ';' character.",
                "topicName",
            ));
        }
        if subscription_name.contains(SEPARATOR) {
            return Err(argument(
                "Subscription name must not contain the ';' character.",
                "subscriptionName",
            ));
        }
        Ok(format!("{topic_name}{SEPARATOR}{subscription_name}"))
    }

    /// Port of the internal `ValidateScript`: adds what is wrong with the script's entries to
    /// `errors` (C#'s `QueueSinkConfiguration.Validate` does this for Service Bus sinks).
    pub fn validate_script(script: &QueueSinkScript, errors: &mut Vec<String>) {
        for entry in &script.queues {
            if let Some(error) = validate_entry(entry) {
                errors.push(format!(
                    "Script '{}': {error}",
                    script.name.as_deref().unwrap_or_default()
                ));
            }
        }
    }
}

fn argument(message: &str, parameter: &str) -> Error {
    Error::invalid_argument(format!("{message} (Parameter '{parameter}')"))
}

// Port of ValidateEntry and TryParseSubscription.
fn validate_entry(entry: &str) -> Option<String> {
    if entry.trim().is_empty() {
        return Some("Azure Service Bus source entry cannot be empty.".to_owned());
    }
    if entry.contains(SEPARATOR) {
        let parts: Vec<&str> = entry.split(SEPARATOR).collect();
        let valid = parts.len() == 2 && parts.iter().all(|p| !p.trim().is_empty());
        if !valid {
            return Some(format!(
                "Azure Service Bus subscription source '{entry}' is invalid. Use \
                 '<topic>;<subscription>' with a single ';' separator and both parts non-empty."
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_validates_entries() {
        assert!(AzureServiceBusSinkSource::queue(" ").is_err());
        assert!(AzureServiceBusSinkSource::queue("a;b").is_err());
        assert!(AzureServiceBusSinkSource::subscription("t", " ").is_err());
        assert!(AzureServiceBusSinkSource::subscription("t;x", "s").is_err());

        let script =
            QueueSinkScript::new("s", ["orders", "t;sub", "a;b;c", ";x", " "], "put(this)");
        let mut errors = Vec::new();
        AzureServiceBusSinkSource::validate_script(&script, &mut errors);
        assert_eq!(
            errors,
            [
                "Script 's': Azure Service Bus subscription source 'a;b;c' is invalid. Use '<topic>;<subscription>' with a single ';' separator and both parts non-empty.",
                "Script 's': Azure Service Bus subscription source ';x' is invalid. Use '<topic>;<subscription>' with a single ';' separator and both parts non-empty.",
                "Script 's': Azure Service Bus source entry cannot be empty.",
            ]
        );
    }
}
