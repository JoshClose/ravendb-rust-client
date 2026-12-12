//! The counter commands against the requests the C# client builds
//! (`tests/fixtures/commands/requests_counters.json`).

use super::*;
use crate::documents::operations::fixture_support::{Fixtures, node, operation};

#[test]
fn counter_requests_match_csharp() {
    let fixtures = Fixtures::new(include_str!(
        "../../../../tests/fixtures/commands/requests_counters.json"
    ));
    let node = node();
    let check = |case: &str, op: GetCountersOperation| fixtures.check(case, &operation(op), &node);

    let batch = CounterBatch::new(vec![
        DocumentCountersOperation::new(
            "users/1",
            vec![
                CounterOperation::increment("likes", 5),
                CounterOperation::delete("dislikes"),
            ],
        ),
        DocumentCountersOperation::new("users/2", vec![CounterOperation::get("views")]),
    ])
    .reply_with_all_nodes_values(true);
    fixtures.check(
        "counter_batch",
        &operation(CounterBatchOperation::new(batch)),
        &node,
    );
    fixtures.check(
        "counter_batch_default",
        &operation(CounterBatchOperation::new(CounterBatch::default())),
        &node,
    );

    check(
        "get_counters_one",
        GetCountersOperation::single("users/1 é", "likes ü"),
    );
    check(
        "get_counters_many",
        GetCountersOperation::new("users/1", ["likes", "dis likes", "likes"]),
    );
    check("get_counters_all", GetCountersOperation::all("users/1"));
    check(
        "get_counters_one_full",
        GetCountersOperation::single("users/1", "likes").return_full_results(true),
    );
    check(
        "get_counters_many_full",
        GetCountersOperation::new("users/1", ["a", "b"]).return_full_results(true),
    );
    check(
        "get_counters_all_full",
        GetCountersOperation::all("users/1").return_full_results(true),
    );
    let long: Vec<String> = (0..120).map(|i| format!("counter-{i:03}")).collect();
    let mut with_duplicate = long.clone();
    with_duplicate.push("counter-000".to_owned());
    check(
        "get_counters_long",
        GetCountersOperation::new("users/1", with_duplicate),
    );
    check(
        "get_counters_long_full",
        GetCountersOperation::new("users/1", long).return_full_results(true),
    );

    fixtures.assert_all_checked();
}
