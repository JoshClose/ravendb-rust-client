//! The compare exchange commands against the requests the C# client builds
//! (`tests/fixtures/commands/requests_compare_exchange.json`).

use super::*;
use crate::documents::operations::fixture_support::{Fixtures, node, operation};
use serde_json::{Map, Value, json};

#[test]
fn compare_exchange_requests_match_csharp() {
    let fixtures = Fixtures::new(include_str!(
        "../../../../tests/fixtures/commands/requests_compare_exchange.json"
    ));
    let node = node();

    fixtures.check(
        "cmpxchg_put_string",
        &operation(PutCompareExchangeValueOperation::new(
            "users/1 é",
            "John".to_owned(),
            0,
        )),
        &node,
    );
    // Property order follows the value, as with Newtonsoft.
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Person {
        name: String,
        age: i32,
        tags: Vec<String>,
    }
    fixtures.check(
        "cmpxchg_put_object",
        &operation(PutCompareExchangeValueOperation::new(
            "emails/a@b.c",
            Person {
                name: "John".into(),
                age: 30,
                tags: vec!["a".into(), "b".into()],
            },
            5,
        )),
        &node,
    );
    fixtures.check(
        "cmpxchg_put_number",
        &operation(PutCompareExchangeValueOperation::new("counter", 42_i64, 7)),
        &node,
    );
    fixtures.check(
        "cmpxchg_put_null",
        &operation(PutCompareExchangeValueOperation::new(
            "nothing",
            Option::<String>::None,
            0,
        )),
        &node,
    );
    let metadata: Map<String, Value> = json!({
        "@expires": "2030-01-01T00:00:00.0000000Z",
        "Custom": "x",
    })
    .as_object()
    .cloned()
    .unwrap();
    fixtures.check(
        "cmpxchg_put_metadata",
        &operation(
            PutCompareExchangeValueOperation::new("users/2", "Jane".to_owned(), 0)
                .metadata(metadata),
        ),
        &node,
    );

    fixtures.check(
        "cmpxchg_get",
        &operation(GetCompareExchangeValueOperation::<String>::new("users/1 é").unwrap()),
        &node,
    );
    fixtures.check(
        "cmpxchg_get_node_tag",
        &operation(
            GetCompareExchangeValueOperation::<String>::new("users/1")
                .unwrap()
                .node_tag("B"),
        ),
        &node,
    );
    fixtures.check(
        "cmpxchg_get_values_keys",
        &operation(GetCompareExchangeValuesOperation::<String>::new(["users/1", "a b/é"]).unwrap()),
        &node,
    );
    fixtures.check(
        "cmpxchg_get_values_starts_with",
        &operation(
            GetCompareExchangeValuesOperation::<String>::starts_with("users/ é")
                .start(10)
                .page_size(25),
        ),
        &node,
    );
    fixtures.check(
        "cmpxchg_get_values_starts_with_only",
        &operation(GetCompareExchangeValuesOperation::<String>::starts_with(
            "users/",
        )),
        &node,
    );
    fixtures.check(
        "cmpxchg_get_values_all",
        &operation(
            GetCompareExchangeValuesOperation::<String>::starts_with("")
                .start(0)
                .page_size(1024),
        ),
        &node,
    );
    fixtures.check(
        "cmpxchg_delete",
        &operation(DeleteCompareExchangeValueOperation::<String>::new(
            "users/1 é",
            5,
        )),
        &node,
    );

    fixtures.assert_all_checked();
}
