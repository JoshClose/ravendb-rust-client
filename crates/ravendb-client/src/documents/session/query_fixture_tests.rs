//! Checks the document query builder against `tests/fixtures/queries/queries.json`: for each
//! case, the RQL (`Display`), and the URL (with the query hash) and body of the query command,
//! or the builder error. The fixtures were captured from `RavenDB.Client` 6.2.24 (the
//! generator is in `tests/fixtures/queries/generator`); the queries are repeated here.

use super::abstract_document_query::QueryIncludes;
use super::*;
use crate::DocumentStore;
use crate::documents::commands::QueryCommand;
use crate::documents::queries::explanation::{ExplanationOptions, Explanations};
use crate::documents::queries::highlighting::{HighlightingOptions, Highlightings};
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::{
    GroupBy, ProjectionBehavior, QueryData, QueryOperator, SearchOperator,
};
use crate::exceptions::Result;
use crate::http::{RavenCommand, ServerNode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

static FIXTURES: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../tests/fixtures/queries/queries.json")).unwrap()
});

/// Cases with an object parameter, whose query hash differs from C#'s.
const COMPLEX_PARAMETERS: &[&str] = &[
    "highlight_options",
    "explanations_options",
    "mlt_using_document_query_options",
    "mlt_using_json_options",
    "mlt_using_any_document_options",
    "mlt_base_document",
    "facet_options",
    "facet_default_options",
    "facet_object",
    "suggest_options",
    "suggest_default_options",
    "suggest_options_nulls",
    "suggest_object_terms",
    "shard_context_ids",
    "shard_context_prefixes",
];

static CHECKED: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

#[derive(Debug, Serialize, Deserialize, crate::Document)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    name: String,
    age: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)]
struct NameAndAge {
    name: String,
    age: i32,
}

fn store() -> DocumentStore {
    DocumentStore::builder()
        .urls(["http://127.0.0.1:8080"])
        .database("db")
        .initialize()
        .expect("store")
}

/// What a query produced: its RQL and request, or the error.
enum Outcome {
    Query {
        rql: String,
        url: String,
        body: Value,
    },
    Error(String),
}

fn outcome<T, M>(query: &DocumentQuery<'_, T, M>) -> Outcome {
    let rql = query.to_string();
    match query.index_query() {
        Ok(index_query) => request(rql, index_query),
        Err(error) => Outcome::Error(error.to_string()),
    }
}

fn raw_outcome<T, M>(query: &RawDocumentQuery<'_, T, M>) -> Outcome {
    let rql = query.to_string();
    match query.index_query() {
        Ok(index_query) => request(rql, index_query),
        Err(error) => Outcome::Error(error.to_string()),
    }
}

fn request(rql: String, index_query: crate::documents::queries::IndexQuery) -> Outcome {
    let command = QueryCommand::new(index_query, Duration::from_secs(43_200)).unwrap();
    let request = command
        .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
        .unwrap();
    let body = request.body.as_ref().expect("a body").as_bytes();
    Outcome::Query {
        rql,
        url: request.url,
        body: serde_json::from_slice(body).unwrap(),
    }
}

fn check(case: &str, outcome: Outcome) {
    let expected = FIXTURES
        .get(case)
        .unwrap_or_else(|| panic!("no fixture named {case}"));
    match (outcome, expected.get("error")) {
        (Outcome::Query { rql, url, body }, None) => {
            assert_eq!(rql, expected["rql"].as_str().unwrap(), "{case}: rql");
            let expected_body: Value =
                serde_json::from_str(expected["body"].as_str().unwrap()).unwrap();
            assert_eq!(body, expected_body, "{case}: body");
            if COMPLEX_PARAMETERS.contains(&case) {
                // C# hashes an object parameter as its blittable bytes; the Rust hash of the
                // JSON text differs (it is only a cache key).
                let path = |url: &str| url.split_once("?queryHash=").map(|(p, _)| p.to_owned());
                assert_eq!(
                    path(&url),
                    path(expected["url"].as_str().unwrap()),
                    "{case}: url"
                );
            } else {
                assert_eq!(
                    url,
                    expected["url"].as_str().unwrap(),
                    "{case}: url (query hash)"
                );
            }
        }
        (Outcome::Error(error), Some(message)) => {
            let message = message.as_str().unwrap();
            assert!(
                error.contains(message),
                "{case}: expected an error with {message:?}, got {error:?}"
            );
        }
        (Outcome::Query { rql, .. }, Some(message)) => {
            panic!("{case}: expected the error {message}, got the query {rql}")
        }
        (Outcome::Error(error), None) => panic!("{case}: unexpected error {error}"),
    }
    CHECKED.lock().unwrap().insert(case.to_owned());
}

/// Runs `build` on a query of `User` in a fresh session and checks the result.
fn case<R, M>(
    name: &str,
    build: impl for<'s> FnOnce(DocumentQuery<'s, User>) -> DocumentQuery<'s, R, M>,
) {
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = build(session.query::<User>());
    check(name, outcome(&query));
}

#[test]
fn from_clauses() {
    case("collection", |q| q);
    let store = store();
    let mut session = store.open_session().unwrap();
    check(
        "index",
        outcome(&session.query_index::<User>("UsersByName")),
    );
    check(
        "explicit_collection",
        outcome(&session.query_collection::<User>("People")),
    );
    check(
        "index_and_collection",
        outcome(&session.advanced().document_query::<User>(
            Some("UsersByName"),
            Some("People"),
            false,
        )),
    );
    check("dynamic_all_docs", outcome(&session.query::<Value>()));
}

#[test]
fn where_clauses() {
    case("where_equals_string", |q| q.where_equals("Name", "John"));
    case("where_equals_int", |q| q.where_equals("Age", 30));
    case("where_equals_long", |q| {
        q.where_equals("Age", 3_000_000_000_i64)
    });
    case("where_equals_double", |q| q.where_equals("Score", 1.5));
    case("where_equals_float", |q| q.where_equals("Score", 0.1_f32));
    case("where_equals_large_double", |q| {
        q.where_equals("Score", 1e20)
    });
    case("where_equals_small_double", |q| {
        q.where_equals("Score", 1e-7)
    });
    case("where_equals_bool", |q| q.where_equals("Active", true));
    case("where_equals_null", |q| {
        q.where_equals("Name", None::<String>)
    });
    case("where_equals_exact", |q| {
        q.where_equals_exact("Name", "John")
    });
    case("where_equals_id", |q| q.where_equals("Id", "users/1"));
    case("where_equals_nested", |q| {
        q.where_equals("Address.City", "London")
    });
    case("where_equals_escaped", |q| {
        q.where_equals("First Name", "John")
    });
    case("where_equals_keyword", |q| q.where_equals("Select", "x"));
    case("where_equals_string_array", |q| {
        q.where_equals("Tags", ["a", "b"])
    });
    case("where_equals_cmpxchg", |q| {
        q.where_equals_method("Name", CmpXchg::value("names/john"))
    });
    case("where_not_equals", |q| q.where_not_equals("Name", "John"));
    case("where_not_equals_exact", |q| {
        q.where_not_equals_exact("Name", "John")
    });
    case("where_in", |q| q.where_in("Age", [1, 2, 3]));
    case("where_in_exact", |q| q.where_in_exact("Name", ["a", "b"]));
    case("where_starts_with", |q| q.where_starts_with("Name", "J"));
    case("where_ends_with", |q| q.where_ends_with("Name", "n"));
    case("where_starts_with_exact", |q| {
        q.where_starts_with_exact("Name", "J")
    });
    case("where_between", |q| q.where_between("Age", 18, 65));
    case("where_between_open_start", |q| {
        q.where_between("Age", None::<i32>, 65)
    });
    case("where_between_open_end", |q| {
        q.where_between("Age", 18, None::<i32>)
    });
    case("where_greater_than", |q| q.where_greater_than("Age", 18));
    case("where_greater_than_or_equal", |q| {
        q.where_greater_than_or_equal("Age", 18)
    });
    case("where_less_than", |q| q.where_less_than("Age", 18));
    case("where_less_than_or_equal", |q| {
        q.where_less_than_or_equal("Age", 18)
    });
    case("where_greater_than_null", |q| {
        q.where_greater_than("Age", None::<i32>)
    });
    case("where_less_than_null", |q| {
        q.where_less_than("Age", None::<i32>)
    });
    case("where_exists", |q| q.where_exists("Address"));
    case("where_regex", |q| q.where_regex("Name", "^J.*"));
    case("where_lucene", |q| q.where_lucene("Name", "Jo*"));
    case("where_lucene_exact", |q| {
        q.where_lucene_exact("Name", "Jo*")
    });
    case("contains_any", |q| q.contains_any("Tags", ["a", "b"]));
    case("contains_all", |q| q.contains_all("Tags", ["a", "b"]));
    case("contains_any_empty", |q| {
        q.contains_any("Tags", Vec::<String>::new())
    });
    case("where_in_empty", |q| {
        q.where_in("Tags", Vec::<String>::new())
    });
}

#[test]
fn search_operators_and_subclauses() {
    case("search", |q| q.search("Name", "John Jane"));
    case("search_and", |q| {
        q.search_with("Name", "John Jane", SearchOperator::And)
    });
    case("search_boost", |q| {
        q.search("Name", "John").boost(2.0).search("Tags", "x")
    });
    case("and_or_not", |q| {
        q.where_equals("Name", "A")
            .and_also()
            .not()
            .where_equals("Age", 1)
            .or_else()
            .where_exists("Tags")
    });
    case("subclauses", |q| {
        q.open_subclause()
            .where_equals("Name", "A")
            .or_else()
            .where_equals("Name", "B")
            .close_subclause()
            .and_also()
            .where_greater_than("Age", 18)
    });
    case("not_subclause", |q| {
        q.not()
            .open_subclause()
            .where_equals("Name", "A")
            .close_subclause()
    });
    case("not_first", |q| q.not().where_equals("Name", "A"));
    case("boost_subclause", |q| {
        q.open_subclause()
            .where_equals("Name", "A")
            .close_subclause()
            .boost(3.0)
    });
    case("and_also_wrapping", |q| {
        q.where_equals("Name", "A")
            .or_else()
            .where_equals("Name", "B")
            .and_also_wrapping_previous()
            .where_equals("Age", 1)
    });
    case("default_operator_or", |q| {
        q.using_default_operator(QueryOperator::Or)
            .where_equals("Name", "A")
            .where_equals("Name", "B")
    });
    case("default_operator_and", |q| {
        q.where_equals("Name", "A").where_equals("Age", 3)
    });
    case("fuzzy", |q| q.where_equals("Name", "Jon").fuzzy(0.5));
    case("proximity", |q| q.search("Name", "John Smith").proximity(2));
    case("intersect", |q| {
        q.where_equals("Name", "A")
            .intersect()
            .where_equals("Age", 1)
    });
    case("add_parameter", |q| {
        q.where_lucene("Name", "$p").add_parameter("p", "x")
    });
}

#[test]
fn ordering_paging_and_distinct() {
    case("order_by", |q| q.order_by("Name"));
    case("order_by_long", |q| {
        q.order_by_with("Age", OrderingType::Long)
    });
    case("order_by_double_descending", |q| {
        q.order_by_descending_with("Score", OrderingType::Double)
    });
    case("order_by_alphanumeric", |q| {
        q.order_by_with("Name", OrderingType::AlphaNumeric)
    });
    case("order_by_sorter", |q| q.order_by_sorter("Name", "MySorter"));
    case("order_by_descending_sorter", |q| {
        q.order_by_descending_sorter("Name", "MySorter")
    });
    case("order_by_score", |q| {
        q.order_by_score().order_by_score_descending()
    });
    case("order_by_id", |q| q.order_by("Id"));
    case("random_ordering", |q| q.random_ordering());
    case("random_ordering_seed", |q| {
        q.random_ordering_with_seed("it's")
    });
    case("where_order_by", |q| {
        q.where_greater_than("Age", 1)
            .order_by("Name")
            .order_by_descending_with("Age", OrderingType::Long)
    });
    case("skip_take", |q| q.skip(10).take(5));
    case("take", |q| q.take(5));
    case("skip", |q| q.skip(5));
    case("distinct", |q| q.distinct());
}

#[test]
fn projections() {
    case("select_fields", |q| {
        q.select_fields::<NameAndAge>(["Name", "Age"])
    });
    case("select_fields_id", |q| {
        q.select_fields::<NameAndAge>(["Id", "Name"])
    });
    case("distinct_select_fields", |q| {
        q.distinct().select_fields::<NameAndAge>(["Name"])
    });
    case("select_fields_behavior", |q| {
        q.select_fields::<NameAndAge>(["Name"])
            .projection(ProjectionBehavior::FromDocumentOrThrow)
    });
    case("select_fields_query_data", |q| {
        q.select_fields_with::<NameAndAge>(QueryData::new(
            ["Name", "Address.City"],
            ["Name", "City"],
        ))
    });
    case("select_fields_query_data_behavior", |q| {
        q.select_fields_with::<NameAndAge>(
            QueryData::new(["Name"], ["Name"]).projection_behavior(ProjectionBehavior::FromIndex),
        )
    });
    case("select_custom_function", |q| {
        q.select_fields_with::<NameAndAge>(QueryData::custom_function("u", "{ Name: u.Name }"))
    });
    case("select_time_series_raw", |q| {
        q.select_time_series::<crate::documents::queries::time_series::TimeSeriesRawResult>(
            "from Heartrate",
        )
    });
    case("select_time_series_aggregation", |q| {
        q.where_equals("Name", "A")
            .select_time_series::<crate::documents::queries::time_series::TimeSeriesAggregationResult>(
                "from Heartrate between '2024-01-01' and '2024-02-01' group by '1 day' select max(), min()",
            )
    });
    case("project_into", |q| q.project_into::<NameAndAge>());
    case("project_into_twice", |q| {
        q.project_into::<NameAndAge>().project_into::<NameAndAge>()
    });
    case("where_select_order", |q| {
        q.where_equals("Name", "A")
            .order_by_with("Age", OrderingType::Long)
            .select_fields::<NameAndAge>(["Name", "Age"])
    });
}

#[test]
fn includes_and_outputs() {
    case("include", |q| q.include("FriendId"));
    case("include_nested", |q| q.include("Address.CityId"));
    case("include_quoted", |q| q.include("Friends[].Id"));
    case("include_two", |q| {
        q.include("FriendId").include("Address.CityId")
    });
    case("wait_default", |q| q.wait_for_non_stale_results(None));
    case("no_tracking_no_caching", |q| q.no_tracking().no_caching());

    let store = store();
    let mut session = store.open_session().unwrap();
    let mut stats = QueryStatistics::default();
    let query = session
        .query::<User>()
        .statistics(&mut stats)
        .wait_for_non_stale_results(Some(Duration::from_secs(15)));
    check("statistics_wait", outcome(&query));
    drop(query);

    let mut highlightings = Highlightings::default();
    let query = session.query::<User>().search("Name", "John").highlight(
        "Name",
        128,
        2,
        &mut highlightings,
    );
    check("highlight", outcome(&query));
    drop(query);

    let mut highlightings = Highlightings::default();
    let options = HighlightingOptions {
        group_key: Some("Name".to_owned()),
        pre_tags: Some(vec!["<b>".to_owned()]),
        post_tags: Some(vec!["</b>".to_owned()]),
    };
    let query = session
        .query::<User>()
        .search("Name", "John")
        .highlight_with("Name", 128, 2, &options, &mut highlightings);
    check("highlight_options", outcome(&query));
    drop(query);

    let mut explanations = Explanations::default();
    let query = session
        .query::<User>()
        .search("Name", "John")
        .include_explanations(&mut explanations);
    check("explanations", outcome(&query));
    drop(query);

    let mut explanations = Explanations::default();
    let options = ExplanationOptions {
        group_key: Some("Name".to_owned()),
    };
    let query = session
        .query::<User>()
        .search("Name", "John")
        .include_explanations_with(&options, &mut explanations);
    check("explanations_options", outcome(&query));
    drop(query);

    let mut timings = QueryTimings::default();
    let query = session.query::<User>().timings(&mut timings);
    check("timings", outcome(&query));
    drop(query);

    let mut timings = QueryTimings::default();
    let mut highlightings = Highlightings::default();
    let query = session
        .query::<User>()
        .include("FriendId")
        .search("Name", "x")
        .highlight("Name", 50, 1, &mut highlightings)
        .timings(&mut timings);
    check("include_highlight_timings", outcome(&query));
}

/// Runs the include hook of the session's include builder on a query of `User`.
fn include_case(name: &str, includes: QueryIncludes) {
    let store = store();
    let mut session = store.open_session().unwrap();
    let mut query = session.query::<User>();
    query.inner_mut().apply(|q| q.include_builder(includes));
    check(name, outcome(&query));
}

#[test]
fn includes_of_other_kinds() {
    use crate::documents::operations::time_series::{
        AbstractTimeSeriesRange, TimeSeriesCountRange, TimeSeriesRange, TimeSeriesRangeType,
        TimeSeriesTimeRange,
    };
    use crate::util::TimeValue;
    use chrono::TimeZone;

    let utc = |y, mo, d, h, mi, s| chrono::Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap();
    let time_series = |range: AbstractTimeSeriesRange| QueryIncludes {
        time_series: vec![(String::new(), vec![range])],
        ..QueryIncludes::default()
    };
    include_case(
        "include_builder_documents",
        QueryIncludes {
            documents: vec!["FriendId".into()],
            ..QueryIncludes::default()
        },
    );
    include_case(
        "include_counter",
        QueryIncludes {
            counters: vec![(String::new(), false, vec!["likes".into()])],
            ..QueryIncludes::default()
        },
    );
    include_case(
        "include_counters",
        QueryIncludes {
            counters: vec![(
                String::new(),
                false,
                vec!["likes".into(), "dislikes".into()],
            )],
            ..QueryIncludes::default()
        },
    );
    include_case(
        "include_all_counters",
        QueryIncludes {
            counters: vec![(String::new(), true, Vec::new())],
            ..QueryIncludes::default()
        },
    );
    include_case(
        "include_time_series_range",
        time_series(AbstractTimeSeriesRange::Range(
            TimeSeriesRange::new("Heartrate")
                .from(utc(2024, 1, 2, 3, 4, 5))
                .to(utc(2024, 2, 3, 0, 0, 0)),
        )),
    );
    include_case(
        "include_time_series_all",
        time_series(AbstractTimeSeriesRange::Range(TimeSeriesRange::new(
            "Heartrate",
        ))),
    );
    include_case(
        "include_time_series_last_time",
        time_series(AbstractTimeSeriesRange::Time(TimeSeriesTimeRange::new(
            "Heartrate",
            TimeValue::from_minutes(10),
            TimeSeriesRangeType::Last,
        ))),
    );
    include_case(
        "include_time_series_last_count",
        time_series(AbstractTimeSeriesRange::Count(TimeSeriesCountRange::new(
            "Heartrate",
            5,
            TimeSeriesRangeType::Last,
        ))),
    );
    include_case(
        "include_revisions_before",
        QueryIncludes {
            revisions_before: Some(utc(2024, 1, 2, 3, 4, 5)),
            ..QueryIncludes::default()
        },
    );
    include_case(
        "include_revisions_path",
        QueryIncludes {
            revisions_by_change_vector: vec!["FriendId".into()],
            ..QueryIncludes::default()
        },
    );
    include_case(
        "include_compare_exchange_value",
        QueryIncludes {
            compare_exchange_values: vec!["FriendId".into()],
            ..QueryIncludes::default()
        },
    );

    let store = store();
    let mut session = store.open_session().unwrap();
    let mut timings = QueryTimings::default();
    let mut query = session.query::<User>();
    query.inner_mut().apply(|q| {
        q.include_builder(QueryIncludes {
            documents: vec!["FriendId".into()],
            counters: vec![(String::new(), false, vec!["likes".into()])],
            compare_exchange_values: vec!["Name".into()],
            ..QueryIncludes::default()
        })
    });
    let query = query.timings(&mut timings);
    check("include_mixed", outcome(&query));
}

#[test]
fn group_by_and_filter() {
    case("group_by_count", |q| {
        q.group_by(["Address.City"])
            .select_whole_key()
            .select_count()
    });
    case("group_by_key_projected", |q| {
        q.group_by(["Address.City"])
            .select_key_as(Some("Address.City"), "City")
            .select_count_as("Total")
    });
    case("group_by_sum", |q| {
        q.group_by(["Name"]).select_whole_key().select_sum(["Age"])
    });
    case("group_by_sum_projected", |q| {
        q.group_by(["Name"]).select_whole_key().select_sum([
            GroupByField::projected("Age", "TotalAge"),
            GroupByField::new("Score"),
        ])
    });
    case("group_by_array", |q| {
        q.group_by([GroupBy::array("Tags")])
            .select_whole_key()
            .select_count()
    });
    case("group_by_multiple", |q| {
        q.group_by(["Name", "Age"])
            .select_key("Name")
            .select_key("Age")
            .select_count()
    });
    case("group_by_where_order", |q| {
        q.group_by(["Name"])
            .select_whole_key()
            .select_count()
            .where_greater_than("Count", 1)
            .order_by_descending_with("Count", OrderingType::Long)
    });
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session
        .query_index::<User>("UsersByName")
        .group_by(["Name"])
        .select_count();
    check("group_by_index", outcome(&query));
    drop(query);

    case("filter", |q| {
        q.where_equals("Name", "A").filter(|f| {
            f.equals("Age", 30);
        })
    });
    case("filter_limit", |q| {
        q.filter_with_limit(10, |f| {
            f.greater_than("Age", 18).and_also().less_than("Age", 65);
        })
    });
    case("filter_not_or", |q| {
        q.filter(|f| {
            f.not()
                .equals("Age", 1)
                .or_else()
                .open_subclause()
                .equals("Name", "x")
                .close_subclause();
        })
    });
}

#[test]
fn raw_queries() {
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session
        .raw_query::<User>("from Users where Age > $age")
        .add_parameter("age", 18);
    check("raw_query", raw_outcome(&query));
    drop(query);
    let query = session.raw_query::<User>("from Users").skip(1).take(2);
    check("raw_query_paging", raw_outcome(&query));
    drop(query);
    let query = session
        .advanced()
        .raw_query::<User>("from Users")
        .wait_for_non_stale_results(Some(Duration::from_secs(3)))
        .projection(ProjectionBehavior::FromIndex);
    check("raw_query_wait", raw_outcome(&query));
}

#[test]
fn shard_context() {
    case("shard_context_ids", |q| {
        q.shard_context(|b| {
            b.by_document_id("users/1")
                .by_document_ids(["USERS/1", "users/2"]);
        })
        .where_equals("Name", "A")
    });
    case("shard_context_prefixes", |q| {
        q.shard_context(|b| {
            b.by_prefix("users/").by_prefixes(["Users/", "orders/"]);
        })
    });
    case("shard_context_twice", |q| {
        q.shard_context(|b| {
            b.by_document_id("users/1");
        })
        .shard_context(|b| {
            b.by_document_id("users/2");
        })
    });
}

#[test]
fn builder_errors() {
    case("error_and_after_or", |q| {
        q.where_equals("Name", "A").or_else().and_also()
    });
    case("error_or_first", |q| q.or_else());
    case("error_double_distinct", |q| q.distinct().distinct());
    case("error_unclosed_subclause", |q| {
        q.open_subclause().where_equals("Name", "A")
    });
    case("error_parameter_twice", |q| {
        q.add_parameter("p", 1).add_parameter("p", 2)
    });
    case("error_random_seed_empty", |q| {
        q.random_ordering_with_seed("")
    });
    case("error_boost_negative", |q| {
        q.where_equals("Name", "A").boost(-1.0)
    });
    case("error_proximity_not_search", |q| {
        q.where_equals("Name", "A").proximity(1)
    });
    case("error_fuzzy_not_equals", |q| {
        q.search("Name", "A").fuzzy(0.5)
    });
    case("error_filter_limit_zero", |q| {
        q.filter_with_limit(0, |f| {
            f.equals("Age", 1);
        })
    });
}

/// Runs `build` on a query of the index `index` in a fresh session and checks the result.
fn index_case<R, M>(
    name: &str,
    index: &str,
    build: impl for<'s> FnOnce(DocumentQuery<'s, User>) -> DocumentQuery<'s, R, M>,
) {
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = build(session.query_index::<User>(index));
    check(name, outcome(&query));
}

const POLYGON: &str = "POLYGON((-80 30, -80 35, -85 35, -85 30, -80 30))";

#[test]
fn spatial() {
    use crate::documents::indexes::spatial::{SpatialRelation, SpatialUnits};
    use crate::documents::queries::spatial::DynamicSpatialField;
    let indexed = |name: &str, build: fn(DocumentQuery<'_, User>) -> DocumentQuery<'_, User>| {
        index_case(name, "Users/ByLocation", build);
    };
    indexed("spatial_within_radius", |q| {
        q.spatial("Location", |f| f.within_radius(10.0, 32.1, -85.4))
    });
    indexed("spatial_within_radius_km", |q| {
        q.spatial("Location", |f| {
            f.within_radius(10.0, 32.1, -85.4)
                .units(SpatialUnits::Kilometers)
        })
    });
    indexed("spatial_within_radius_miles_error", |q| {
        q.spatial("Location", |f| {
            f.within_radius(2.5, 32.1, -85.4)
                .units(SpatialUnits::Miles)
                .distance_error_pct(0.05)
        })
    });
    indexed("spatial_relates_within", |q| {
        q.spatial("Location", |f| {
            f.relates_to_shape(POLYGON, SpatialRelation::Within)
        })
    });
    indexed("spatial_relates_contains", |q| {
        q.spatial("Location", |f| {
            f.relates_to_shape(POLYGON, SpatialRelation::Contains)
        })
    });
    indexed("spatial_relates_disjoint", |q| {
        q.spatial("Location", |f| {
            f.relates_to_shape(POLYGON, SpatialRelation::Disjoint)
        })
    });
    indexed("spatial_relates_intersects_units", |q| {
        q.spatial("Location", |f| {
            f.relates_to_shape("CIRCLE(32.1 -85.4 d=10)", SpatialRelation::Intersects)
                .units(SpatialUnits::Miles)
                .distance_error_pct(0.1)
        })
    });
    indexed("spatial_intersects", |q| {
        q.spatial("Location", |f| f.intersects(POLYGON))
    });
    indexed("spatial_contains_units", |q| {
        q.spatial("Location", |f| {
            f.contains(POLYGON).units(SpatialUnits::Kilometers)
        })
    });
    indexed("spatial_disjoint_error", |q| {
        q.spatial("Location", |f| f.disjoint(POLYGON).distance_error_pct(0.3))
    });
    indexed("spatial_within", |q| {
        q.spatial("Location", |f| f.within(POLYGON))
    });
    indexed("spatial_within_units_error", |q| {
        q.spatial("Location", |f| {
            f.within(POLYGON)
                .units(SpatialUnits::Miles)
                .distance_error_pct(0.2)
        })
    });
    case("spatial_dynamic_point", |q| {
        q.spatial_dynamic(DynamicSpatialField::point("Latitude", "Longitude"), |f| {
            f.within_radius(10.0, 32.1, -85.4)
        })
    });
    case("spatial_dynamic_wkt", |q| {
        q.spatial_dynamic(DynamicSpatialField::wkt("Shape"), |f| f.intersects(POLYGON))
    });
    indexed("spatial_dynamic_static_index", |q| {
        q.spatial_dynamic(DynamicSpatialField::point("Latitude", "Longitude"), |f| {
            f.within_radius(10.0, 32.1, -85.4)
        })
    });
    indexed("within_radius_of", |q| {
        q.within_radius_of("Location", 10.0, 32.1, -85.4)
    });
    indexed("within_radius_of_units_error", |q| {
        q.within_radius_of_with(
            "Location",
            10.0,
            32.1,
            -85.4,
            Some(SpatialUnits::Kilometers),
            0.01,
        )
    });
    indexed("relates_to_shape", |q| {
        q.relates_to_shape("Location", POLYGON, SpatialRelation::Within)
    });
    indexed("relates_to_shape_units_error", |q| {
        q.relates_to_shape_with(
            "Location",
            POLYGON,
            SpatialRelation::Intersects,
            Some(SpatialUnits::Miles),
            0.05,
        )
    });
    indexed("spatial_and_where", |q| {
        q.where_equals("Name", "A")
            .within_radius_of("Location", 10.0, 32.1, -85.4)
            .or_else()
            .relates_to_shape("Location", POLYGON, SpatialRelation::Disjoint)
    });
    indexed("spatial_not", |q| {
        q.not().within_radius_of("Location", 10.0, 32.1, -85.4)
    });
    case("spatial_dynamic_not", |q| {
        q.not()
            .spatial_dynamic(DynamicSpatialField::point("Latitude", "Longitude"), |f| {
                f.within_radius(10.0, 32.1, -85.4)
            })
    });
    indexed("order_by_distance", |q| {
        q.order_by_distance("Location", 32.1, -85.4)
    });
    indexed("order_by_distance_round", |q| {
        q.order_by_distance_rounded("Location", 32.1, -85.4, 0.5)
    });
    indexed("order_by_distance_wkt", |q| {
        q.order_by_distance_wkt("Location", "POINT(-85.4 32.1)")
    });
    indexed("order_by_distance_wkt_round", |q| {
        q.order_by_distance_wkt_rounded("Location", "POINT(-85.4 32.1)", 2.0)
    });
    indexed("order_by_distance_descending", |q| {
        q.order_by_distance_descending("Location", 32.1, -85.4)
    });
    indexed("order_by_distance_descending_round", |q| {
        q.order_by_distance_descending_rounded("Location", 32.1, -85.4, 0.5)
    });
    indexed("order_by_distance_descending_wkt", |q| {
        q.order_by_distance_descending_wkt("Location", "POINT(-85.4 32.1)")
    });
    indexed("order_by_distance_descending_wkt_round", |q| {
        q.order_by_distance_descending_wkt_rounded("Location", "POINT(-85.4 32.1)", 2.0)
    });
    case("order_by_distance_dynamic_point", |q| {
        q.order_by_distance_dynamic(
            DynamicSpatialField::point("Latitude", "Longitude"),
            32.1,
            -85.4,
        )
    });
    case("order_by_distance_dynamic_point_round", |q| {
        q.order_by_distance_dynamic(
            DynamicSpatialField::point("Latitude", "Longitude").round_to(100.0),
            32.1,
            -85.4,
        )
    });
    case("order_by_distance_dynamic_wkt", |q| {
        q.order_by_distance_dynamic_wkt(DynamicSpatialField::wkt("Shape"), "POINT(-85.4 32.1)")
    });
    case("order_by_distance_dynamic_wkt_round", |q| {
        q.order_by_distance_dynamic_wkt(
            DynamicSpatialField::wkt("Shape").round_to(0.5),
            "POINT(-85.4 32.1)",
        )
    });
    case("order_by_distance_descending_dynamic_point", |q| {
        q.order_by_distance_descending_dynamic(
            DynamicSpatialField::point("Latitude", "Longitude").round_to(10.0),
            32.1,
            -85.4,
        )
    });
    case("order_by_distance_descending_dynamic_wkt", |q| {
        q.order_by_distance_descending_dynamic_wkt(
            DynamicSpatialField::wkt("Shape"),
            "POINT(-85.4 32.1)",
        )
    });
    indexed("order_by_distance_dynamic_static_index", |q| {
        q.order_by_distance_dynamic(
            DynamicSpatialField::point("Latitude", "Longitude"),
            32.1,
            -85.4,
        )
    });
    indexed("spatial_where_order", |q| {
        q.within_radius_of("Location", 10.0, 32.1, -85.4)
            .order_by_distance("Location", 32.1, -85.4)
            .take(5)
    });
}

#[test]
fn more_like_this() {
    use crate::documents::queries::more_like_this::{MoreLikeThisBase, MoreLikeThisOptions};
    let articles = |name: &str, build: fn(DocumentQuery<'_, User>) -> DocumentQuery<'_, User>| {
        index_case(name, "Articles/ByBody", build);
    };
    articles("mlt_using_document_query", |q| {
        q.more_like_this(|b| {
            b.using_document(|q| q.where_equals("id()", "articles/1"));
        })
    });
    articles("mlt_using_document_query_options", |q| {
        q.more_like_this(|b| {
            b.using_document(|q| q.where_equals("id()", "articles/1"))
                .with_options(
                    MoreLikeThisOptions::new()
                        .fields(["Body"])
                        .minimum_term_frequency(1)
                        .minimum_document_frequency(1),
                );
        })
    });
    articles("mlt_using_document_query_two_clauses", |q| {
        q.more_like_this(|b| {
            b.using_document(|q| {
                q.where_equals("Category", "x")
                    .or_else()
                    .where_starts_with("Name", "A")
            });
        })
    });
    articles("mlt_using_json", |q| {
        q.more_like_this(|b| {
            b.using_document_json(r#"{ "Body": "Isn't it nice to have" }"#);
        })
    });
    articles("mlt_using_json_options", |q| {
        q.more_like_this(|b| {
            b.using_document_json(r#"{ "Body": "x" }"#).with_options(
                MoreLikeThisOptions::new()
                    .minimum_term_frequency(2)
                    .maximum_query_terms(10)
                    .maximum_number_of_tokens_parsed(100)
                    .minimum_word_length(3)
                    .maximum_word_length(20)
                    .minimum_document_frequency(1)
                    .maximum_document_frequency(1000)
                    .maximum_document_frequency_percentage(50)
                    .boost(true)
                    .boost_factor(1.5)
                    .stop_words_document_id("Config/Stopwords")
                    .fields(["Body", "Title"]),
            );
        })
    });
    articles("mlt_using_any_document", |q| {
        q.more_like_this(|b| {
            b.using_any_document();
        })
    });
    articles("mlt_using_any_document_options", |q| {
        q.more_like_this(|b| {
            b.using_any_document().with_options(
                MoreLikeThisOptions::new().stop_words_document_id("Config/Stopwords"),
            );
        })
    });
    articles("mlt_base_document", |q| {
        q.more_like_this_base(
            MoreLikeThisBase::using_document("{}")
                .with_options(MoreLikeThisOptions::new().boost(false)),
        )
    });
    articles("mlt_base_any_document", |q| {
        q.more_like_this_base(MoreLikeThisBase::using_any_document())
    });
    articles("mlt_and_where", |q| {
        q.more_like_this(|b| {
            b.using_document(|q| q.where_equals("id()", "articles/1"));
        })
        .and_also()
        .where_equals("Category", "news")
    });
    articles("mlt_implicit_operator", |q| {
        q.more_like_this(|b| {
            b.using_document(|q| q.where_equals("id()", "articles/1"));
        })
        .where_equals("Category", "news")
    });
    articles("where_then_mlt", |q| {
        q.where_equals("Category", "news").more_like_this(|b| {
            b.using_document_json("{}");
        })
    });
    articles("mlt_not_where_or", |q| {
        q.not()
            .where_equals("Category", "old")
            .or_else()
            .more_like_this(|b| {
                b.using_document(|q| q.where_equals("id()", "articles/1"));
            })
    });
}

#[test]
fn more_like_this_without_a_source_fails() {
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session
        .query_index::<User>("Articles/ByBody")
        .more_like_this(|_| {});
    assert!(matches!(
        query.index_query(),
        Err(crate::Error::InvalidArgument { .. })
    ));
}

/// Every fixture has a Rust counterpart (run after the other tests in this module, in any
/// order: it builds the missing ones itself by name only to report them).
#[test]
fn every_fixture_is_checked() {
    // The other tests may run in parallel; run them here too so the set is complete.
    from_clauses();
    where_clauses();
    search_operators_and_subclauses();
    ordering_paging_and_distinct();
    projections();
    includes_and_outputs();
    includes_of_other_kinds();
    shard_context();
    group_by_and_filter();
    raw_queries();
    facets();
    suggestions();
    builder_errors();
    spatial();
    more_like_this();
    let checked = CHECKED.lock().unwrap();
    let missing: Vec<&String> = FIXTURES.keys().filter(|k| !checked.contains(*k)).collect();
    assert!(
        missing.is_empty(),
        "fixtures without a Rust check: {missing:?}"
    );
}

#[test]
fn queries_are_send() {
    fn assert_send<T: Send>(_: &T) {}
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session.query::<User>().where_equals("Name", "x");
    assert_send(&query);
    let future = std::future::IntoFuture::into_future(query);
    assert_send(&future);
    drop(future);
    let future = session.query::<User>().first_or_none();
    assert_send(&future);
    drop(future);
    let future = session
        .raw_query::<User>("from Users")
        .as_projection::<Value>()
        .to_list();
    assert_send(&future);
    drop(future);
    let future = session
        .query::<User>()
        .aggregate_by(|f| f.by_field("Region"))
        .into_future();
    assert_send(&future);
    drop(future);
    let future = session
        .query::<User>()
        .suggest_using(|b| b.by_field("Name", "x"))
        .into_future();
    assert_send(&future);
}

// ---- facets and suggestions -----------------------------------------------------------

fn index_query_outcome(
    rql: String,
    index_query: Result<crate::documents::queries::IndexQuery>,
) -> Outcome {
    match index_query {
        Ok(index_query) => request(rql, index_query),
        Err(error) => Outcome::Error(error.to_string()),
    }
}

/// Runs `build` on a query of `User` in a fresh session and checks the aggregation query.
fn facet_case(
    name: &str,
    build: impl for<'s> FnOnce(DocumentQuery<'s, User>) -> AggregationDocumentQuery<'s, User>,
) {
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = build(session.query::<User>());
    check(
        name,
        index_query_outcome(query.to_string(), query.index_query()),
    );
}

/// Runs `build` on a query of `User` in a fresh session and checks the suggestion query.
fn suggest_case(
    name: &str,
    build: impl for<'s> FnOnce(DocumentQuery<'s, User>) -> SuggestionDocumentQuery<'s, User>,
) {
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = build(session.query::<User>());
    check(
        name,
        index_query_outcome(query.to_string(), query.index_query()),
    );
}

#[test]
fn facets() {
    use crate::documents::queries::facets::{
        Facet, FacetAggregation, FacetAggregationField, FacetBase, FacetOptions, FacetTermSortMode,
        RangeBuilder, RangeFacet,
    };
    let age = || RangeBuilder::for_path("Age");

    facet_case("facet_by_field", |q| {
        q.aggregate_by(|f| f.by_field("Region"))
    });
    facet_case("facet_display_name", |q| {
        q.aggregate_by(|f| f.by_field("Region").with_display_name("Area"))
    });
    facet_case("facet_display_name_same", |q| {
        q.aggregate_by(|f| f.by_field("Region").with_display_name("Region"))
    });
    facet_case("facet_display_name_escaped", |q| {
        q.aggregate_by(|f| f.by_field("Region").with_display_name("The Area"))
    });
    facet_case("facet_keyword_field", |q| {
        q.aggregate_by(|f| f.by_field("Order"))
    });
    facet_case("facet_escaped_field", |q| {
        q.aggregate_by(|f| f.by_field("First Name"))
    });
    facet_case("facet_all_results", |q| q.aggregate_by(|f| f.all_results()));
    facet_case("facet_options", |q| {
        q.aggregate_by(|f| {
            f.by_field("Region").with_options(
                FacetOptions::new()
                    .with_term_sort_mode(FacetTermSortMode::CountDesc)
                    .with_start(1)
                    .with_page_size(5)
                    .with_include_remaining_terms(true),
            )
        })
    });
    facet_case("facet_default_options", |q| {
        q.aggregate_by(|f| f.by_field("Region").with_options(FacetOptions::new()))
    });
    facet_case("facet_aggregations", |q| {
        q.aggregate_by(|f| {
            f.by_field("Region")
                .sum_on("Age")
                .min_on("Age")
                .max_on_as("Score", "MaxScore")
                .average_on("Score")
        })
    });
    facet_case("facet_aggregations_grouped", |q| {
        q.aggregate_by(|f| {
            f.by_field("Region")
                .sum_on("Age")
                .min_on("Age")
                .sum_on("Score")
                .sum_on("Age")
        })
    });
    facet_case("facet_aggregation_keyword_name", |q| {
        q.aggregate_by(|f| f.by_field("Region").sum_on_as("Age", "Order"))
    });
    facet_case("facet_all_results_aggregation", |q| {
        q.aggregate_by(|f| f.all_results().sum_on("Age"))
    });
    facet_case("facet_ranges", |q| {
        q.aggregate_by(|f| {
            f.by_ranges([
                age().is_less_than(18),
                age().is_greater_than_or_equal_to(18).is_less_than(65),
                age().is_greater_than_or_equal_to(65),
            ])
        })
    });
    facet_case("facet_ranges_between", |q| {
        q.aggregate_by(|f| {
            f.by_ranges([age()
                .is_greater_than_or_equal_to(18)
                .is_less_than_or_equal_to(65)])
        })
    });
    facet_case("facet_ranges_reversed", |q| {
        q.aggregate_by(|f| f.by_ranges([age().is_less_than(65).is_greater_than(18)]))
    });
    facet_case("facet_ranges_inclusive_mixed", |q| {
        q.aggregate_by(|f| {
            f.by_ranges([
                age().is_greater_than(18).is_less_than_or_equal_to(65),
                age().is_less_than_or_equal_to(18),
            ])
        })
    });
    facet_case("facet_ranges_double", |q| {
        q.aggregate_by(|f| {
            f.by_ranges([
                RangeBuilder::for_path("Score").is_greater_than(1.5),
                RangeBuilder::for_path("Score").is_less_than_or_equal_to(1.5),
            ])
        })
    });
    facet_case("facet_ranges_display_aggregation", |q| {
        q.aggregate_by(|f| {
            f.by_ranges([
                age().is_less_than(18),
                age().is_greater_than_or_equal_to(18),
            ])
            .with_display_name("Ages")
            .sum_on("Score")
            .average_on_as("Score", "AvgScore")
        })
    });
    facet_case("facet_ranges_invalid", |q| {
        q.aggregate_by(|f| f.by_ranges([age().is_greater_than(65).is_less_than(18)]))
    });
    facet_case("facet_range_strings", |q| {
        q.aggregate_by_facet(RangeFacet::new(["Age < 18", "Age >= 18"]).with_display_name("Ages"))
    });
    facet_case("facet_object", |q| {
        q.aggregate_by_facet(
            Facet::new("Region").with_display_name("R").with_options(
                FacetOptions::new().with_term_sort_mode(FacetTermSortMode::ValueDesc),
            ),
        )
    });
    facet_case("facet_object_keyword", |q| {
        q.aggregate_by_facet(Facet::new("Order"))
    });
    facet_case("facet_object_aggregations", |q| {
        q.aggregate_by_facet(
            Facet::new("Region")
                .with_aggregation(
                    FacetAggregation::Max,
                    FacetAggregationField::new("Age").with_display_name("Oldest"),
                )
                .with_aggregation(FacetAggregation::Min, FacetAggregationField::new("Age")),
        )
    });
    facet_case("facet_multiple", |q| {
        q.aggregate_by(|f| f.by_field("Region"))
            .and_aggregate_by(|f| f.by_ranges([age().is_less_than(18)]))
            .and_aggregate_by_facet(Facet::new("Tags"))
    });
    facet_case("facet_list", |q| {
        q.aggregate_by_facets([
            FacetBase::from(Facet::new("Region")),
            RangeFacet::new(["Age < 1"]).into(),
        ])
    });
    facet_case("facet_using_setup", |q| q.aggregate_using("facets/1"));
    facet_case("facet_using_setup_and_facet", |q| {
        q.aggregate_using("facets/1")
            .and_aggregate_by(|f| f.by_field("Region"))
    });
    facet_case("facet_where", |q| {
        q.where_equals("Name", "A")
            .aggregate_by(|f| f.by_field("Region"))
    });
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session
        .query_index::<User>("UsersByRegion")
        .aggregate_by(|f| f.by_field("Region"));
    check(
        "facet_index",
        index_query_outcome(query.to_string(), query.index_query()),
    );
    drop(query);
    let query = session
        .query::<User>()
        .select_fields::<NameAndAge>(["Name"])
        .aggregate_by(|f| f.by_field("Region"));
    check(
        "facet_after_select",
        index_query_outcome(query.to_string(), query.index_query()),
    );
    drop(query);
    facet_case("facet_after_distinct", |q| {
        q.distinct().aggregate_by(|f| f.by_field("Region"))
    });
    let query = session
        .raw_query::<User>("from Users select facet(Region)")
        .wait_for_non_stale_results(None);
    check("facet_raw", raw_outcome(&query));
}

#[test]
fn suggestions() {
    use crate::documents::queries::suggestions::{
        StringDistanceTypes, SuggestionOptions, SuggestionSortMode, SuggestionWithTerm,
        SuggestionWithTerms,
    };

    suggest_case("suggest_term", |q| {
        q.suggest_using(|b| b.by_field("Name", "jhon"))
    });
    suggest_case("suggest_terms", |q| {
        q.suggest_using(|b| b.by_field_terms("Name", ["jhon", "jon"]))
    });
    suggest_case("suggest_display_name", |q| {
        q.suggest_using(|b| {
            b.by_field("Name", "jhon")
                .with_display_name("NameSuggestions")
        })
    });
    suggest_case("suggest_display_name_escaped", |q| {
        q.suggest_using(|b| {
            b.by_field("Name", "jhon")
                .with_display_name("Name Suggestions")
        })
    });
    suggest_case("suggest_display_name_same", |q| {
        q.suggest_using(|b| b.by_field("Name", "jhon").with_display_name("Name"))
    });
    suggest_case("suggest_options", |q| {
        q.suggest_using(|b| {
            b.by_field("Name", "jhon").with_options(
                SuggestionOptions::new()
                    .with_accuracy(Some(0.4))
                    .with_page_size(20)
                    .with_distance(Some(StringDistanceTypes::JaroWinkler))
                    .with_sort_mode(SuggestionSortMode::Popularity),
            )
        })
    });
    suggest_case("suggest_default_options", |q| {
        q.suggest_using(|b| {
            b.by_field("Name", "jhon")
                .with_options(SuggestionOptions::new())
        })
    });
    suggest_case("suggest_options_nulls", |q| {
        q.suggest_using(|b| {
            b.by_field("Name", "jhon").with_options(
                SuggestionOptions::new()
                    .with_distance(None)
                    .with_accuracy(None)
                    .with_sort_mode(SuggestionSortMode::None),
            )
        })
    });
    suggest_case("suggest_object", |q| {
        q.suggest_using_suggestion(
            SuggestionWithTerm::new("Name", "jhon").with_display_field("Names"),
        )
    });
    suggest_case("suggest_object_terms", |q| {
        q.suggest_using_suggestion(
            SuggestionWithTerms::new("Name", ["a", "b"])
                .with_options(SuggestionOptions::new().with_page_size(3)),
        )
    });
    suggest_case("suggest_multiple", |q| {
        q.suggest_using(|b| b.by_field("Name", "jhon"))
            .and_suggest_using(|b| b.by_field("Tags", "x"))
    });
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session
        .query_index::<User>("UsersByName")
        .suggest_using(|b| b.by_field("Name", "jhon"));
    check(
        "suggest_index",
        index_query_outcome(query.to_string(), query.index_query()),
    );
    drop(query);
    suggest_case("suggest_after_where", |q| {
        q.where_equals("Name", "a")
            .suggest_using(|b| b.by_field("Name", "jhon"))
    });
    suggest_case("suggest_same_field", |q| {
        q.suggest_using(|b| b.by_field("Name", "jhon"))
            .and_suggest_using(|b| b.by_field("Name", "x"))
    });
    let query = session
        .query::<User>()
        .select_fields::<NameAndAge>(["Name"])
        .suggest_using(|b| b.by_field("Name", "jhon"));
    check(
        "suggest_after_select",
        index_query_outcome(query.to_string(), query.index_query()),
    );
    drop(query);
    suggest_case("suggest_after_order_by", |q| {
        q.order_by("Name")
            .suggest_using(|b| b.by_field("Name", "jhon"))
    });
    suggest_case("suggest_empty_terms", |q| {
        q.suggest_using(|b| b.by_field_terms("Name", Vec::<String>::new()))
    });
}

/// Compile-time check of the result types of tracked and projected queries.
#[allow(dead_code)]
async fn _result_types(session: &mut DocumentSession) -> Result<()> {
    let _: Vec<Doc<User>> = session.query::<User>().await?;
    let _: Vec<NameAndAge> = session.query::<User>().project_into::<NameAndAge>().await?;
    Ok(())
}
