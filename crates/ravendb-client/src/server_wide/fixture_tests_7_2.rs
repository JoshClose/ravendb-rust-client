//! The RavenDB 7.2 cases of `tests/fixtures/server_wide/requests.json` (captured from
//! `RavenDB.Client` 7.2.11): server-wide connection strings, the single sign-on fields of
//! certificate edits, and the Snowflake and AI entry points of `DatabaseRecordBuilder`.

use super::{CHECKED, FIXTURES, check, fixture, node, server};
use crate::documents::operations::ai::{
    AiConnectionString, AiModelType, ChunkingMethod, ChunkingOptions, EmbeddingPathConfiguration,
    EmbeddingsGenerationConfiguration, OllamaSettings,
};
use crate::documents::operations::connection_strings::ConnectionStringType;
use crate::documents::operations::etl::snowflake::{
    SnowflakeConnectionString, SnowflakeEtlConfiguration, SnowflakeEtlTable,
};
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::documents::operations::etl::{RavenConnectionString, Transformation};
use crate::http::RavenCommand;
use crate::server_wide::operations::certificates::{
    DatabaseAccess, EditClientCertificateOperation, EditClientCertificateParameters,
    SecurityClearance, SsoIdentifier, SsoProvider,
};
use crate::server_wide::operations::connection_strings::{
    GetServerWideConnectionStringsOperation, PutServerWideConnectionStringOperation,
    RemoveServerWideConnectionStringOperation, ServerWideConnectionString,
};
use crate::server_wide::operations::{CreateDatabaseOperation, DatabaseRecordBuilder};
use serde_json::Value;

pub(super) fn check_all() {
    certificates();
    server_wide_connection_strings();
    record_builder();
}

/// `expected`, with every property `actual` has besides it null (or computed): C#'s `ToJson`
/// leaves out some unset settings that the serializer writes as `null`.
fn assert_json_covers(case: &str, path: &str, actual: &Value, expected: &Value) {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            for (key, value) in expected {
                let path = format!("{path}.{key}");
                let mine = actual.get(key).unwrap_or(&Value::Null);
                assert_json_covers(case, &path, mine, value);
            }
            for (key, value) in actual {
                // The serializer also writes Ollama's computed `Endpoint`, its `Uri`.
                let computed = key == "Endpoint" && actual.get("Uri") == Some(value);
                if !expected.contains_key(key) && !computed {
                    assert!(value.is_null(), "{case}: {path}.{key} is not in C#'s body");
                }
            }
        }
        _ => assert_eq!(actual, expected, "{case}: {path}"),
    }
}

/// Like `check`, but compares the body as JSON: C# flattens a server-wide connection string
/// with its `ToJson`, which orders (and sometimes leaves out) properties differently.
fn check_flattened(case: &str, command: &impl RavenCommand) {
    let expected = &FIXTURES[case];
    let request = command.create_request(&node()).unwrap();
    assert_eq!(
        request.method.as_str(),
        expected["method"],
        "{case}: method"
    );
    assert_eq!(
        request.url,
        expected["url"].as_str().unwrap(),
        "{case}: url"
    );
    let body: Value = serde_json::from_slice(request.body.as_ref().unwrap().as_bytes()).unwrap();
    let expected_body: Value = serde_json::from_str(expected["body"].as_str().unwrap()).unwrap();
    assert_json_covers(case, "$", &body, &expected_body);
    assert_eq!(
        command.is_read_request(),
        expected["is_read_request"],
        "{case}: read"
    );
    assert_eq!(
        command.raft_unique_request_id().is_some(),
        expected["raft"],
        "{case}: raft"
    );
    CHECKED.lock().unwrap().insert(case.to_owned());
}

/// A case where C# throws: Rust fails with the same message.
fn check_error<T>(case: &str, result: crate::exceptions::Result<T>) {
    let expected = FIXTURES[case]["error"].as_str().unwrap();
    let message = expected.split_once(": ").unwrap().1;
    let error = result.err().unwrap_or_else(|| panic!("{case}: no error"));
    assert!(
        error.to_string().contains(message),
        "{case}: {error} (expected {message})"
    );
    CHECKED.lock().unwrap().insert(case.to_owned());
}

fn certificates() {
    check(
        "edit_client_certificate_disabled",
        &server(EditClientCertificateOperation::new(
            EditClientCertificateParameters::new(
                "0123456789ABCDEF",
                "renamed",
                Vec::<(String, DatabaseAccess)>::new(),
                SecurityClearance::Operator,
            )
            .disabled(true),
        )),
    );
    let mut sso = EditClientCertificateParameters::new(
        "0123456789ABCDEF",
        "sso user",
        [("db1", DatabaseAccess::ReadWrite)],
        SecurityClearance::ValidUser,
    );
    sso.sso_server_public_key_pinning_hashes = Some(vec!["hash1".into(), "hash2".into()]);
    sso.allow_any_sso_server = Some(false);
    sso.sso_identifiers = Some(vec![
        SsoIdentifier::new(SsoProvider::Google, "user@example.com"),
        SsoIdentifier::new(SsoProvider::Microsoft, "user").domain("corp.example.com"),
    ]);
    check(
        "edit_client_certificate_sso",
        &server(EditClientCertificateOperation::new(sso)),
    );
    let mut cleared = EditClientCertificateParameters::new(
        "0123456789ABCDEF",
        "sso user",
        Vec::<(String, DatabaseAccess)>::new(),
        SecurityClearance::ValidUser,
    );
    cleared.sso_server_public_key_pinning_hashes = Some(Vec::new());
    cleared.allow_any_sso_server = Some(true);
    cleared.sso_identifiers = Some(Vec::new());
    check(
        "edit_client_certificate_sso_cleared",
        &server(EditClientCertificateOperation::new(cleared)),
    );
}

fn raven_server_wide() -> ServerWideConnectionString {
    ServerWideConnectionString::new(RavenConnectionString::new(
        "swcs/raven",
        "target",
        ["http://a:8080", "http://b:8080"],
    ))
    .excluding(["excluded1", "excluded2"])
}

fn sql_server_wide() -> ServerWideConnectionString {
    ServerWideConnectionString::new(SqlConnectionString::new(
        "swcs/sql",
        "Server=localhost;Database=test;",
        "Npgsql",
    ))
}

fn ollama(name: &str) -> AiConnectionString {
    AiConnectionString::new(name, AiModelType::TextEmbeddings).with_ollama(OllamaSettings::new(
        "http://localhost:11434",
        "mxbai-embed-large",
    ))
}

/// A connection string with only a name, as C#'s remove operation needs.
fn named<C: Named>(mut connection_string: C, name: &str) -> C {
    connection_string.set_name(name);
    connection_string
}

trait Named {
    fn set_name(&mut self, name: &str);
}

impl Named for RavenConnectionString {
    fn set_name(&mut self, name: &str) {
        self.name = Some(name.to_owned());
    }
}

impl Named for SqlConnectionString {
    fn set_name(&mut self, name: &str) {
        self.name = Some(name.to_owned());
    }
}

fn server_wide_connection_strings() {
    check(
        "get_server_wide_connection_strings",
        &server(GetServerWideConnectionStringsOperation::new()),
    );
    check(
        "get_server_wide_connection_strings_named",
        &server(
            GetServerWideConnectionStringsOperation::by_name(
                "swcs/a b&c",
                ConnectionStringType::Raven,
            )
            .unwrap(),
        ),
    );
    check(
        "get_server_wide_connection_strings_name_only",
        &server(
            GetServerWideConnectionStringsOperation::by_name(
                "swcs/raven",
                ConnectionStringType::None,
            )
            .unwrap(),
        ),
    );
    check_error(
        "get_server_wide_connection_strings_blank_name",
        GetServerWideConnectionStringsOperation::by_name(" ", ConnectionStringType::Raven),
    );

    check_flattened(
        "put_server_wide_connection_string",
        &server(PutServerWideConnectionStringOperation::new(raven_server_wide()).unwrap()),
    );
    check_flattened(
        "put_server_wide_connection_string_sql",
        &server(PutServerWideConnectionStringOperation::new(sql_server_wide()).unwrap()),
    );
    check_flattened(
        "put_server_wide_connection_string_snowflake",
        &server(
            PutServerWideConnectionStringOperation::new(
                ServerWideConnectionString::new(SnowflakeConnectionString::new(
                    "swcs/snowflake",
                    "account=acc;user=usr;",
                ))
                .excluding(["db1"]),
            )
            .unwrap(),
        ),
    );
    let mut ai = ollama("swcs/ai");
    ai.identifier = Some("swcs-ai".to_owned());
    check_flattened(
        "put_server_wide_connection_string_ai",
        &server(
            PutServerWideConnectionStringOperation::new(ServerWideConnectionString::new(ai))
                .unwrap(),
        ),
    );
    check_error(
        "put_server_wide_connection_string_empty",
        PutServerWideConnectionStringOperation::new(ServerWideConnectionString::default()),
    );

    check(
        "remove_server_wide_connection_string",
        &server(
            RemoveServerWideConnectionStringOperation::new(&named(
                RavenConnectionString::default(),
                "swcs/a b&c",
            ))
            .unwrap(),
        ),
    );
    check(
        "remove_server_wide_connection_string_sql",
        &server(
            RemoveServerWideConnectionStringOperation::new(&named(
                SqlConnectionString::default(),
                "swcs/sql",
            ))
            .unwrap(),
        ),
    );
    check_error(
        "remove_server_wide_connection_string_unnamed",
        RemoveServerWideConnectionStringOperation::new(&RavenConnectionString::default()),
    );
}

fn record_builder() {
    let mut etl = SnowflakeEtlConfiguration::new(
        "to snowflake",
        "snow",
        [Transformation::new(
            "orders",
            "loadToOrders({ Total: this.Total });",
            ["Orders"],
        )],
    );
    etl.snowflake_tables = vec![SnowflakeEtlTable::new("Orders", "Id")];
    let chunking = ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 256);
    let mut embeddings = EmbeddingsGenerationConfiguration::new("embeddings", "ollama", "Products")
        .with_path(EmbeddingPathConfiguration::new("Name", chunking.clone()));
    embeddings.chunking_options_for_querying = Some(chunking);
    let record = DatabaseRecordBuilder::regular("db")
        .unwrap()
        .add_snowflake_connection_string(SnowflakeConnectionString::new(
            "snow",
            "account=acc;user=usr;",
        ))
        .unwrap()
        .add_ai_connection_string(ollama("ollama"))
        .unwrap()
        .add_snowflake_etl(etl)
        .add_embeddings_generation(embeddings);
    check(
        "create_database_with_ai_and_snowflake",
        &server(CreateDatabaseOperation::new(record).unwrap()),
    );
}

#[test]
fn server_wide_connection_strings_read_as_csharp_writes_them() {
    for (file, expected) in [
        ("server_wide_connection_string.json", raven_server_wide()),
        ("server_wide_connection_string_sql.json", sql_server_wide()),
    ] {
        let json = fixture(file);
        let read: ServerWideConnectionString = serde_json::from_str(&json).unwrap();
        assert_eq!(read, expected, "{file}");
        let written = serde_json::to_value(&read).unwrap();
        assert_json_covers(file, "$", &written, &serde_json::from_str(&json).unwrap());
    }
}
