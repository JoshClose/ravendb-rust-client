//! Port of `Raven.Client/Documents/Operations/ETL/Transformation.cs`: an ETL script and the
//! collections it runs on.
//!
//! [`Transformation::validate`] runs the same checks as C#'s `Validate` (it is what the server
//! runs too). C#'s `Validate` also records what it found in internal properties
//! (`IsEmptyScript`, `IsAddingAttachments`, the behavior functions, …) for the server's use;
//! here they always keep their defaults, but are still written, as C#'s serializer writes
//! them. Not ported: the internal `Compare` (the server compares configurations).

use super::EtlType;
use crate::exceptions::{Error, Result};
use crate::http::server_node::null_as_default;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const LOAD_TO: &str = "loadTo";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid regex")
}

// Port of the regexes of Transformation, CountersTransformation and TimeSeriesTransformation.
static LOAD_TO_METHOD: LazyLock<Regex> = LazyLock::new(|| regex(r"loadTo(\w+)"));
static LOAD_TO_METHOD_ALT: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"loadTo\('([\w.]*)'|loadTo\("([\w.]*)""#));
static ADD_COUNTER_METHOD: LazyLock<Regex> = LazyLock::new(|| regex("addCounter"));
static LOAD_COUNTERS_BEHAVIOR_METHOD: LazyLock<Regex> =
    LazyLock::new(|| regex(r"function\s+loadCountersOf(\w+)Behavior\s*\(.+\)"));
static LOAD_COUNTERS_BEHAVIOR_METHOD_NAME: LazyLock<Regex> =
    LazyLock::new(|| regex(r"loadCountersOf(\w+)Behavior"));
static ADD_TIME_SERIES_METHOD: LazyLock<Regex> = LazyLock::new(|| regex("addTimeSeries"));
// C# captures each parameter in a repeated `param` group; Rust's regex has no repeated
// captures, so the parameter list is captured whole and split.
static LOAD_TIME_SERIES_BEHAVIOR_METHOD: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"function\s+(?P<func_name>loadTimeSeriesOf(?P<collection>[A-Za-z]\w*)Behavior)\s*\(\s*(?P<params>[a-zA-Z]\w*\s*(?:,\s*[a-zA-Z]\w*\s*)*)?\s*\)",
    )
});
// https://stackoverflow.com/questions/4204136/does-anyone-have-regular-expression-match-javascript-function
const PARAMETERS_AND_FUNCTION_BODY: &str =
    r"\s*\((?:[^)(]+|\((?:[^)(]+|\([^)(]*\))*\))*\)\s*\{(?:[^}{]+|\{(?:[^}{]+|\{[^}{]*\})*\})*\}";
static DELETE_DOCUMENTS_BEHAVIOR_METHOD: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"(?s)function\s+deleteDocumentsOf(\w+)Behavior{PARAMETERS_AND_FUNCTION_BODY}"
    ))
});
static DELETE_DOCUMENTS_BEHAVIOR_METHOD_NAME: LazyLock<Regex> =
    LazyLock::new(|| regex(r"deleteDocumentsOf(\w+)Behavior"));
static GENERIC_DELETE_DOCUMENTS_BEHAVIOR_METHOD: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"(?s)function\s+deleteDocumentsBehavior{PARAMETERS_AND_FUNCTION_BODY}"
    ))
});
static LEGACY_REPLICATE_TO_METHOD: LazyLock<Regex> = LazyLock::new(|| regex(r"replicateTo(\w+)"));

/// The signature C# reports for time series behavior functions.
const LOAD_TIME_SERIES_BEHAVIOR_SIGNATURE: &str =
    "loadTimeSeriesOf<CollectionName>Behavior(docId, timeSeriesName)";
const LOAD_TIME_SERIES_BEHAVIOR_PARAMS_COUNT: usize = 2;

/// Port of `Transformation`: a script of an ETL task, run on the documents of `collections`
/// (or of every collection, with `apply_to_all_documents`).
///
/// ```
/// use ravendb_client::documents::operations::etl::Transformation;
///
/// let script = Transformation::new("users", "loadToUsers(this);", ["Users"]);
/// assert_eq!(script.collections_from_script(), Some(vec!["Users".to_owned()]));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct Transformation {
    /// Port of `Name`: unique (case-insensitively) within the task.
    pub name: Option<String>,
    /// Port of `Disabled`.
    pub disabled: bool,
    /// Port of `Collections`: the collections the script runs on.
    #[serde(deserialize_with = "null_as_default")]
    pub collections: Vec<String>,
    /// Port of `ApplyToAllDocuments`: run on every document (then `collections` must be
    /// empty).
    pub apply_to_all_documents: bool,
    /// Port of `Script`: the JavaScript transformation. RavenDB ETL accepts an empty script,
    /// which copies documents as they are.
    pub script: Option<String>,
    /// Port of the internal `IsEmptyScript` (always `false` here).
    #[serde(skip_deserializing)]
    is_empty_script: bool,
    /// Port of the internal `CollectionToDeleteDocumentsBehaviorFunction` (always `None`
    /// here).
    #[serde(skip_deserializing)]
    collection_to_delete_documents_behavior_function: Option<HashMap<String, String>>,
    /// Port of the internal `IsAddingAttachments` (always `false` here).
    #[serde(skip_deserializing)]
    is_adding_attachments: bool,
    /// Port of the internal `IsLoadingAttachments` (always `false` here).
    #[serde(skip_deserializing)]
    is_loading_attachments: bool,
    /// Port of `DocumentIdPostfix`: appended to the ids of documents loaded to RavenDB.
    pub document_id_postfix: Option<String>,
}

impl Transformation {
    /// A script named `name` running `script` on the documents of `collections`.
    pub fn new<I, S>(name: impl Into<String>, script: impl Into<String>, collections: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            name: Some(name.into()),
            script: Some(script.into()),
            collections: collections.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// A script named `name` running on every document (`apply_to_all_documents`); `script`
    /// may be `None` for RavenDB ETL, which then copies the documents as they are.
    pub fn for_all_documents(name: impl Into<String>, script: Option<String>) -> Self {
        Self {
            name: Some(name.into()),
            script,
            apply_to_all_documents: true,
            ..Self::default()
        }
    }

    /// Port of `GetCollectionsFromScript`: the targets of the script's `loadTo<Name>(…)` and
    /// `loadTo('Name', …)` calls, in the order C# finds them; `None` when there is none (or no
    /// script).
    pub fn collections_from_script(&self) -> Option<Vec<String>> {
        let script = self.script.as_deref()?;
        let mut collections: Vec<String> = LOAD_TO_METHOD
            .find_iter(script)
            .map(|m| m.as_str()[LOAD_TO.len()..].to_owned())
            .collect();
        collections.extend(LOAD_TO_METHOD_ALT.captures_iter(script).map(|c| {
            c.get(1)
                .or_else(|| c.get(2))
                .map_or_else(String::new, |m| m.as_str().to_owned())
        }));
        if collections.is_empty() {
            None
        } else {
            Some(collections)
        }
    }

    /// Port of `Validate`: adds what is wrong with the script, for an ETL task of `etl_type`,
    /// to `errors`, and returns whether `errors` is empty (as C# does, it counts errors already
    /// in the list). Fails where C# throws: an [`EtlType::Unknown`] type the script needs.
    pub fn validate(&self, errors: &mut Vec<String>, etl_type: &EtlType) -> Result<bool> {
        let name = self.name.as_deref().unwrap_or_default();
        if name.trim().is_empty() {
            errors.push("Script name cannot be empty".to_owned());
        }

        if self.apply_to_all_documents {
            if !self.collections.is_empty() {
                errors.push(format!(
                    "Collections cannot be specified when ApplyToAllDocuments is set. Script name: '{name}'"
                ));
            }
        } else if self.collections.is_empty() {
            errors.push(format!(
                "Collections need be specified or ApplyToAllDocuments has to be set. Script name: '{name}'"
            ));
        }

        let is_sql = *etl_type == EtlType::Sql;
        let mut is_empty_script = false;
        match self.script.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(script) => {
                if LEGACY_REPLICATE_TO_METHOD.is_match(script) {
                    errors.push(format!(
                        "Found `replicateTo<TableName>()` method in '{name}' script which is not supported. If you are using the SQL replication script from RavenDB 3.x version then please use `loadTo<TableName>()` instead."
                    ));
                }
                // C# also records here whether the script adds or loads attachments, for the
                // server; that has no effect on the errors.

                self.validate_counters(script, errors, is_sql);
                self.validate_time_series(script, errors, is_sql);

                let delete_behaviors: Vec<_> = DELETE_DOCUMENTS_BEHAVIOR_METHOD
                    .captures_iter(script)
                    .collect();
                if !delete_behaviors.is_empty() {
                    if is_sql {
                        errors.push(
                            "Delete documents behavior functions aren't supported by SQL ETL"
                                .to_owned(),
                        );
                    } else {
                        for behavior in &delete_behaviors {
                            let function = behavior.get(0).map_or("", |m| m.as_str());
                            let collection = behavior.get(1).map_or("", |m| m.as_str());
                            let function_name = DELETE_DOCUMENTS_BEHAVIOR_METHOD_NAME
                                .find(function)
                                .map_or("", |m| m.as_str());
                            if !self.collections.iter().any(|c| c == collection) {
                                errors.push(format!(
                                    "There is '{function_name}' function defined in '{name}' script while the processed collections ({}) doesn't include '{collection}'. deleteDocumentsOf<CollectionName>Behavior() function is meant to be defined only for documents from collections that are loaded to the same collection on a destination side",
                                    self.quoted_collections()
                                ));
                            }
                        }
                    }
                }

                let generic_delete_behaviors: Vec<_> = GENERIC_DELETE_DOCUMENTS_BEHAVIOR_METHOD
                    .find_iter(script)
                    .collect();
                if !generic_delete_behaviors.is_empty() {
                    if is_sql {
                        errors.push(
                            "Delete documents behavior functions aren't supported by SQL ETL"
                                .to_owned(),
                        );
                    } else if generic_delete_behaviors.len() > 1 {
                        errors.push(
                            "Generic delete behavior function can be defined just once in the script"
                                .to_owned(),
                        );
                    }
                }

                if self
                    .collections_from_script()
                    .is_none_or(|collections| collections.is_empty())
                {
                    // Skip the delete behavior functions to see whether anything is left.
                    let mut actual_script = script.to_owned();
                    for behavior in &delete_behaviors {
                        if let Some(m) = behavior.get(0) {
                            actual_script = actual_script.replace(m.as_str(), "");
                        }
                    }
                    if let [generic] = generic_delete_behaviors.as_slice() {
                        actual_script = actual_script.replace(generic.as_str(), "");
                    }

                    if actual_script.trim().is_empty() {
                        is_empty_script = true;
                    } else {
                        let target_name = match etl_type {
                            EtlType::Raven => "Collection",
                            EtlType::Sql | EtlType::Olap => "Table",
                            EtlType::ElasticSearch => "Index",
                            EtlType::Queue => "Queue",
                            // Like C#, which throws for the 7.2 types too.
                            other => {
                                return Err(Error::invalid_argument(format!(
                                    "Unknown ETL type: {other}"
                                )));
                            }
                        };
                        errors.push(format!(
                            "No `loadTo<{target_name}Name>()` method call found in '{name}' script"
                        ));
                    }
                }
            }
            None => is_empty_script = true,
        }

        if is_empty_script
            && !matches!(
                etl_type,
                EtlType::Raven | EtlType::EmbeddingsGeneration | EtlType::GenAi
            )
        {
            errors.push(format!("Script '{name}' must not be empty"));
        }

        Ok(errors.is_empty())
    }

    /// `'A', 'B'`: the collections as C# lists them in errors.
    fn quoted_collections(&self) -> String {
        self.collections
            .iter()
            .map(|c| format!("'{c}'"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn loads_to(&self, collection: &str) -> bool {
        self.collections_from_script()
            .is_some_and(|collections| collections.iter().any(|c| c == collection))
    }

    /// Port of `CountersTransformation.Validate`.
    fn validate_counters(&self, script: &str, errors: &mut Vec<String>, is_sql: bool) {
        let name = self.name.as_deref().unwrap_or_default();
        if ADD_COUNTER_METHOD.is_match(script) && is_sql {
            errors.push("Adding counters isn't supported by SQL ETL".to_owned());
        }

        let behaviors: Vec<_> = LOAD_COUNTERS_BEHAVIOR_METHOD
            .captures_iter(script)
            .collect();
        if behaviors.is_empty() {
            return;
        }
        if is_sql {
            errors.push("Load counter behavior functions aren't supported by SQL ETL".to_owned());
            return;
        }

        let mut seen = HashSet::new();
        for behavior in &behaviors {
            let signature = behavior.get(0).map_or("", |m| m.as_str());
            let collection = behavior.get(1).map_or("", |m| m.as_str());
            let function_name = LOAD_COUNTERS_BEHAVIOR_METHOD_NAME
                .find(signature)
                .map_or("", |m| m.as_str());
            if !self.collections.iter().any(|c| c == collection) {
                errors.push(format!(
                    "There is '{function_name}' function defined in '{name}' script while the processed collections ({}) doesn't include '{collection}'. loadCountersOf<CollectionName>Behavior() function is meant to be defined only for counters of docs from collections that are loaded to the same collection on a destination side",
                    self.quoted_collections()
                ));
            } else if !self.loads_to(collection) {
                errors.push(format!(
                    "`{function_name}` function where Defined while there is not load to {collection}. Load behavior function apply only if load to default collection"
                ));
            }
            if !seen.insert(collection.to_lowercase()) {
                errors.push(format!(
                    "There are multiple '{function_name}' functions defined"
                ));
            }
        }
    }

    /// Port of `TimeSeriesTransformation.Validate`.
    fn validate_time_series(&self, script: &str, errors: &mut Vec<String>, is_sql: bool) {
        let name = self.name.as_deref().unwrap_or_default();
        if ADD_TIME_SERIES_METHOD.is_match(script) && is_sql {
            errors.push("Adding time series isn't supported by SQL ETL".to_owned());
        }

        let behaviors: Vec<_> = LOAD_TIME_SERIES_BEHAVIOR_METHOD
            .captures_iter(script)
            .collect();
        if behaviors.is_empty() {
            return;
        }
        if is_sql {
            errors
                .push("Load time series behavior functions aren't supported by SQL ETL".to_owned());
            return;
        }

        let mut seen = HashSet::new();
        for behavior in &behaviors {
            let function_name = behavior.name("func_name").map_or("", |m| m.as_str());
            let collection = behavior.name("collection").map_or("", |m| m.as_str());
            let params = behavior
                .name("params")
                .map_or(0, |m| m.as_str().split(',').count());

            if params > LOAD_TIME_SERIES_BEHAVIOR_PARAMS_COUNT {
                // C#'s message, unbalanced quote included.
                errors.push(format!(
                    "'{function_name} function defined with {params}. The signature should be {LOAD_TIME_SERIES_BEHAVIOR_SIGNATURE}"
                ));
            }
            if !self.collections.iter().any(|c| c == collection) {
                errors.push(format!(
                    "There is '{function_name}' function defined in '{name}' script while the processed collections ({}) doesn't include '{collection}'. {LOAD_TIME_SERIES_BEHAVIOR_SIGNATURE} function is meant to be defined only for time series of docs from collections that are loaded to the same collection on a destination side",
                    self.quoted_collections()
                ));
            } else if !self.loads_to(collection) {
                errors.push(format!(
                    "`{function_name}` function where Defined while there is not load to {collection}. Load behavior function apply only if load to default collection"
                ));
            }
            if !seen.insert(collection.to_lowercase()) {
                errors.push(format!(
                    "There are multiple '{function_name}' functions defined"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(script: &Transformation, etl_type: EtlType) -> Vec<String> {
        let mut errors = Vec::new();
        let valid = script.validate(&mut errors, &etl_type).unwrap();
        assert_eq!(valid, errors.is_empty());
        errors
    }

    #[test]
    fn finds_the_collections_a_script_loads_to() {
        let script = Transformation::new(
            "s",
            "loadToUsers(this); loadTo('Orders.Lines', x); loadTo(\"Cars\", y); loadToUsers(z);",
            ["Users"],
        );
        assert_eq!(
            script.collections_from_script().unwrap(),
            ["Users", "Users", "Orders.Lines", "Cars"]
        );
        assert_eq!(
            Transformation::new("s", "var x = 1;", ["Users"]).collections_from_script(),
            None
        );
        assert_eq!(
            Transformation::for_all_documents("s", None).collections_from_script(),
            None
        );
    }

    #[test]
    fn checks_names_and_collections() {
        assert!(
            errors(
                &Transformation::new("users", "loadToUsers(this);", ["Users"]),
                EtlType::Raven
            )
            .is_empty()
        );
        assert!(
            errors(
                &Transformation::for_all_documents("all", None),
                EtlType::Raven
            )
            .is_empty()
        );

        let mut script = Transformation::new(" ", "loadToUsers(this);", Vec::<String>::new());
        assert_eq!(
            errors(&script, EtlType::Raven),
            [
                "Script name cannot be empty",
                "Collections need be specified or ApplyToAllDocuments has to be set. Script name: ' '"
            ]
        );
        script.name = Some("x".into());
        script.apply_to_all_documents = true;
        script.collections = vec!["Users".into()];
        assert_eq!(
            errors(&script, EtlType::Raven),
            ["Collections cannot be specified when ApplyToAllDocuments is set. Script name: 'x'"]
        );
    }

    #[test]
    fn non_raven_targets_need_a_script() {
        let script = Transformation::for_all_documents("all", None);
        assert_eq!(
            errors(&script, EtlType::Sql),
            ["Script 'all' must not be empty"]
        );
        let script = Transformation::new("orders", "var x = this;", ["Orders"]);
        assert_eq!(
            errors(&script, EtlType::ElasticSearch),
            ["No `loadTo<IndexName>()` method call found in 'orders' script"]
        );
        assert_eq!(
            errors(&script, EtlType::Olap),
            ["No `loadTo<TableName>()` method call found in 'orders' script"]
        );
        assert_eq!(
            errors(&script, EtlType::Queue),
            ["No `loadTo<QueueName>()` method call found in 'orders' script"]
        );
        let mut list = Vec::new();
        assert!(
            script
                .validate(&mut list, &EtlType::Unknown("Snowflake".into()))
                .is_err()
        );
    }

    #[test]
    fn sql_rejects_counters_time_series_and_delete_behaviors() {
        let script = Transformation::new(
            "orders",
            "replicateToOrders(this); addCounter('likes'); addTimeSeries(x); loadToOrders(this);\nfunction deleteDocumentsOfOrdersBehavior(docId) { return true; }\nfunction loadCountersOfOrdersBehavior(docId, counter) { return true; }",
            ["Orders"],
        );
        assert_eq!(
            errors(&script, EtlType::Sql),
            [
                "Found `replicateTo<TableName>()` method in 'orders' script which is not supported. If you are using the SQL replication script from RavenDB 3.x version then please use `loadTo<TableName>()` instead.",
                "Adding counters isn't supported by SQL ETL",
                "Load counter behavior functions aren't supported by SQL ETL",
                "Adding time series isn't supported by SQL ETL",
                "Delete documents behavior functions aren't supported by SQL ETL",
            ]
        );
    }

    #[test]
    fn checks_behavior_functions() {
        let script = Transformation::new(
            "users",
            "loadToUsers(this);\nfunction loadCountersOfOrdersBehavior(docId, counter) { return true; }\nfunction loadTimeSeriesOfUsersBehavior(docId, name, extra) { return true; }\nfunction deleteDocumentsOfCarsBehavior(docId) { return true; }\nfunction deleteDocumentsBehavior(docId, collection) { return true; }\nfunction deleteDocumentsBehavior(docId) { return false; }",
            ["Users"],
        );
        assert_eq!(
            errors(&script, EtlType::Raven),
            [
                "There is 'loadCountersOfOrdersBehavior' function defined in 'users' script while the processed collections ('Users') doesn't include 'Orders'. loadCountersOf<CollectionName>Behavior() function is meant to be defined only for counters of docs from collections that are loaded to the same collection on a destination side",
                "'loadTimeSeriesOfUsersBehavior function defined with 3. The signature should be loadTimeSeriesOf<CollectionName>Behavior(docId, timeSeriesName)",
                "There is 'deleteDocumentsOfCarsBehavior' function defined in 'users' script while the processed collections ('Users') doesn't include 'Cars'. deleteDocumentsOf<CollectionName>Behavior() function is meant to be defined only for documents from collections that are loaded to the same collection on a destination side",
                "Generic delete behavior function can be defined just once in the script",
            ]
        );

        // A script made only of delete behavior functions counts as empty.
        let script = Transformation::new(
            "users",
            "function deleteDocumentsOfUsersBehavior(docId) { if (x) { return true; } return false; }",
            ["Users"],
        );
        assert!(errors(&script, EtlType::Raven).is_empty());
        assert_eq!(
            errors(&script, EtlType::ElasticSearch),
            ["Script 'users' must not be empty"]
        );
    }

    #[test]
    fn internal_properties_are_written_but_not_read() {
        let script: Transformation = serde_json::from_str(
            r#"{"Name":"a","Collections":null,"IsEmptyScript":true,"IsAddingAttachments":true}"#,
        )
        .unwrap();
        assert!(script.collections.is_empty());
        assert_eq!(
            serde_json::to_string(&script).unwrap(),
            r#"{"Name":"a","Disabled":false,"Collections":[],"ApplyToAllDocuments":false,"Script":null,"IsEmptyScript":false,"CollectionToDeleteDocumentsBehaviorFunction":null,"IsAddingAttachments":false,"IsLoadingAttachments":false,"DocumentIdPostfix":null}"#
        );
    }
}
