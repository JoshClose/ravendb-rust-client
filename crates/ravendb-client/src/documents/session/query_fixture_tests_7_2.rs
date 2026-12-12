//! The RavenDB 7.2 cases of `tests/fixtures/queries/queries.json` (query tags, nulls ordering,
//! `now()`/`today()` and vector search), and `vector_quantizer.json`. A child of
//! `query_fixture_tests`, whose harness it uses.

use super::*;
use crate::documents::RavenVector;
use crate::documents::indexes::vector::VectorEmbeddingType::{Binary, Int8, Single, Text};
use crate::documents::queries::spatial::DynamicSpatialField;
use crate::documents::queries::vector::{
    VectorEmbeddingField, VectorEmbeddingValue, VectorIndexField, VectorSearchOptions,
    VectorTextField, VectorTextValue, vector_quantizer,
};
use crate::documents::session::{MethodCall, NullsOrdering};

/// Runs every 7.2 check, for `every_fixture_is_checked`.
pub(super) fn check_all() {
    query_tags();
    nulls_ordering();
    server_side_dates();
    vector_search();
    vector_search_errors();
}

/// Marks a fixture C# can build and the Rust API can't, for the reason given.
fn not_representable(case: &str, _reason: &str) {
    assert!(FIXTURES.contains_key(case), "no fixture named {case}");
    CHECKED.lock().unwrap().insert(case.to_owned());
}

#[test]
fn query_tags() {
    case("with_tag", |q| {
        q.where_equals("Name", "A").with_tag("dashboard")
    });
    case("with_tag_escaped", |q| q.with_tag("reports/a b&c=d"));
    case("with_tag_twice", |q| q.with_tag("first").with_tag("second"));
    case("with_tag_projection", |q| {
        q.with_tag("t").select_fields::<NameAndAge>(["Name"])
    });
    case("with_tag_customization", |q| {
        q.customize(|c| {
            c.with_tag("custom");
        })
    });
    case("error_with_tag_blank", |q| q.with_tag(" "));
    case("error_with_tag_empty", |q| q.with_tag(""));
    let store = store();
    let mut session = store.open_session().unwrap();
    let query = session.raw_query::<User>("from Users").with_tag("raw");
    check("with_tag_raw", raw_outcome(&query));
}

#[test]
fn nulls_ordering() {
    use NullsOrdering::{Default, First, Last};
    let indexed = |name: &str, build: fn(DocumentQuery<'_, User>) -> DocumentQuery<'_, User>| {
        index_case(name, "Users/ByLocation", build);
    };
    case("order_by_nulls_first", |q| q.order_by("Name").nulls(First));
    case("order_by_nulls_last", |q| q.order_by("Name").nulls(Last));
    case("order_by_nulls_default", |q| {
        q.order_by("Name").nulls(Default)
    });
    case("order_by_long_nulls_first", |q| {
        q.order_by_with("Age", OrderingType::Long).nulls(First)
    });
    case("order_by_descending_nulls_first", |q| {
        q.order_by_descending("Name").nulls(First)
    });
    case("order_by_descending_double_nulls_last", |q| {
        q.order_by_descending_with("Score", OrderingType::Double)
            .nulls(Last)
    });
    case("order_by_nulls_then_order_by", |q| {
        q.order_by("Name")
            .nulls(Last)
            .order_by_descending_with("Age", OrderingType::Long)
    });
    indexed("order_by_distance_nulls_first", |q| {
        q.order_by_distance("Location", 32.1, -85.4).nulls(First)
    });
    indexed("order_by_distance_round_nulls_last", |q| {
        q.order_by_distance_rounded("Location", 32.1, -85.4, 0.5)
            .nulls(Last)
    });
    indexed("order_by_distance_wkt_nulls_first", |q| {
        q.order_by_distance_wkt("Location", "POINT(-85.4 32.1)")
            .nulls(First)
    });
    indexed("order_by_distance_wkt_round_nulls_last", |q| {
        q.order_by_distance_wkt_rounded("Location", "POINT(-85.4 32.1)", 2.0)
            .nulls(Last)
    });
    indexed("order_by_distance_descending_nulls_last", |q| {
        q.order_by_distance_descending("Location", 32.1, -85.4)
            .nulls(Last)
    });
    indexed("order_by_distance_descending_round_nulls_first", |q| {
        q.order_by_distance_descending_rounded("Location", 32.1, -85.4, 0.5)
            .nulls(First)
    });
    indexed("order_by_distance_descending_wkt_nulls_first", |q| {
        q.order_by_distance_descending_wkt("Location", "POINT(-85.4 32.1)")
            .nulls(First)
    });
    indexed("order_by_distance_descending_wkt_round_nulls_last", |q| {
        q.order_by_distance_descending_wkt_rounded("Location", "POINT(-85.4 32.1)", 2.0)
            .nulls(Last)
    });
    case("order_by_distance_dynamic_point_nulls_first", |q| {
        q.order_by_distance_dynamic(
            DynamicSpatialField::point("Latitude", "Longitude").round_to(100.0),
            32.1,
            -85.4,
        )
        .nulls(First)
    });
    case("order_by_distance_dynamic_wkt_nulls_last", |q| {
        q.order_by_distance_dynamic_wkt(DynamicSpatialField::wkt("Shape"), "POINT(-85.4 32.1)")
            .nulls(Last)
    });
    case(
        "order_by_distance_descending_dynamic_point_nulls_last",
        |q| {
            q.order_by_distance_descending_dynamic(
                DynamicSpatialField::point("Latitude", "Longitude"),
                32.1,
                -85.4,
            )
            .nulls(Last)
        },
    );
    case(
        "order_by_distance_descending_dynamic_wkt_nulls_first",
        |q| {
            q.order_by_distance_descending_dynamic_wkt(
                DynamicSpatialField::wkt("Shape").round_to(0.5),
                "POINT(-85.4 32.1)",
            )
            .nulls(First)
        },
    );
}

#[test]
fn nulls_ordering_needs_a_field_or_distance_ordering() {
    // C# has no NullsOrdering overload for these orderings.
    let builds: [fn(DocumentQuery<'_, User>) -> DocumentQuery<'_, User>; 4] = [
        |q| q.nulls(NullsOrdering::First),
        |q| q.order_by_score().nulls(NullsOrdering::First),
        |q| q.random_ordering().nulls(NullsOrdering::Last),
        |q| {
            q.order_by_sorter("Name", "MySorter")
                .nulls(NullsOrdering::Last)
        },
    ];
    let store = store();
    for build in builds {
        let mut session = store.open_session().unwrap();
        let error = build(session.query::<User>())
            .index_query()
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("NullsOrdering applies to the last ordering"),
            "{error}"
        );
    }
}

#[test]
fn server_side_dates() {
    case("where_greater_than_now", |q| {
        q.where_greater_than_method("Birthday", MethodCall::now())
    });
    case("where_less_than_now_offset", |q| {
        q.where_less_than_method("Birthday", MethodCall::now_with_offset("+30d"))
    });
    case("where_greater_than_or_equal_today", |q| {
        q.where_greater_than_or_equal_method("Birthday", MethodCall::today())
    });
    case("where_less_than_or_equal_today", |q| {
        q.where_less_than_or_equal_method("Birthday", MethodCall::today())
    });
    case("where_equals_now", |q| {
        q.where_equals_method("Birthday", MethodCall::now())
    });
    case("where_not_equals_today", |q| {
        q.where_not_equals_method("Birthday", MethodCall::today())
    });
    case("where_not_now", |q| {
        q.not()
            .where_greater_than_method("Birthday", MethodCall::now_with_offset("-1h"))
    });
    case("where_equals_raven_cmpxchg", |q| {
        q.where_equals_method("Name", MethodCall::cmp_xchg("names/john"))
    });
    case("filter_now", |q| {
        q.filter(|f| {
            f.greater_than_method("Birthday", MethodCall::now())
                .and_also()
                .less_than_method("Birthday", MethodCall::today());
        })
    });
}

#[test]
fn vector_search() {
    let text = || VectorTextField::new("Name");
    let animal = || VectorTextValue::text("animal");
    let floats = || VectorEmbeddingValue::embedding([0.1f32, -0.25, 3.5]);
    let half = || VectorEmbeddingValue::embedding([0.5f32, -1.25]);
    let options = VectorSearchOptions::new;
    case("vector_text", |q| q.vector_search(text(), animal()));
    case("vector_text_similarity", |q| {
        q.vector_search_with(text(), animal(), options().minimum_similarity(0.75))
    });
    case("vector_text_candidates", |q| {
        q.vector_search_with(text(), animal(), options().number_of_candidates(20))
    });
    case("vector_text_all_options", |q| {
        q.vector_search_with(
            text(),
            animal(),
            options()
                .minimum_similarity(0.1)
                .number_of_candidates(5)
                .exact(true),
        )
    });
    case("vector_text_exact", |q| {
        q.vector_search_with(text(), animal(), options().exact(true))
    });
    case("vector_text_int8", |q| {
        q.vector_search(text().target_quantization(Int8), animal())
    });
    case("vector_text_binary", |q| {
        q.vector_search(text().target_quantization(Binary), animal())
    });
    case("vector_text_task", |q| {
        q.vector_search(text().using_task("embeddings-task"), animal())
    });
    case("vector_text_task_int8", |q| {
        q.vector_search(
            text()
                .target_quantization(Int8)
                .using_task("embeddings-task"),
            animal(),
        )
    });
    case("vector_text_value_task", |q| {
        q.vector_search(
            text(),
            VectorTextValue::text_using_task("animal", "embeddings-task"),
        )
    });
    case("vector_texts", |q| {
        q.vector_search(text(), VectorTextValue::texts(["cat", "dog"]))
    });
    case("vector_texts_value_task", |q| {
        q.vector_search(
            text(),
            VectorTextValue::texts_using_task(["cat", "dog"], "embeddings-task"),
        )
    });
    case("vector_for_document", |q| {
        q.vector_search(text(), VectorTextValue::for_document("users/1"))
    });
    case("vector_for_document_task", |q| {
        q.vector_search(
            text().using_task("embeddings-task"),
            VectorTextValue::for_document("users/1"),
        )
    });
    let vector = || VectorEmbeddingField::new("Vector");
    case("vector_embedding_single", |q| {
        q.vector_search(vector(), floats())
    });
    case("vector_embedding_single_int8", |q| {
        q.vector_search(vector().target_quantization(Int8), floats())
    });
    case("vector_embedding_single_binary", |q| {
        q.vector_search(vector().target_quantization(Binary), floats())
    });
    // ByEmbedding(RavenVector<T>): {"@vector": [...]}, hashed as the values.
    case("vector_raven_vector_float", |q| {
        q.vector_search(vector(), RavenVector::from(vec![0.1f32, -0.25, 3.5]))
    });
    case("vector_raven_vector_double", |q| {
        q.vector_search(vector(), RavenVector::from(vec![0.1f64, -0.25, 3.5]))
    });
    case("vector_raven_vector_sbyte", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Int8),
            RavenVector::from(vec![1i8, -2, 127]),
        )
    });
    case("vector_embedding_int8", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Int8),
            VectorEmbeddingValue::embedding([1i8, -2, 127]),
        )
    });
    case("vector_embedding_binary", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Binary),
            VectorEmbeddingValue::embedding([0b1010_0000u8, 255]),
        )
    });
    case("vector_embedding_doubles", |q| {
        q.vector_search(vector(), VectorEmbeddingValue::embedding([0.5f64, -1.25]))
    });
    case("vector_embedding_doubles_inexact", |q| {
        q.vector_search(
            vector(),
            VectorEmbeddingValue::embedding([0.1f64, 1e-8, 3e20]),
        )
    });
    case("vector_embedding_ints", |q| {
        q.vector_search(vector(), VectorEmbeddingValue::embedding([1i32, -2, 3]))
    });
    case("vector_embedding_longs", |q| {
        q.vector_search(vector(), VectorEmbeddingValue::embedding([1i64, -2]))
    });
    let reason = "C# sends an IEnumerable<float> that isn't a float[] as a JSON array; a Rust \
                  f32 embedding is always Base64, like float[] (vector_embedding_single)";
    not_representable("vector_embedding_list", reason);
    not_representable("vector_embedding_list_inexact", reason);
    case("vector_embeddings", |q| {
        q.vector_search(
            vector(),
            VectorEmbeddingValue::embeddings([[0.5f32, -1.25], [2.0, 0.0]]),
        )
    });
    case("vector_embeddings_inexact", |q| {
        q.vector_search(vector(), VectorEmbeddingValue::embeddings([[0.1f32]]))
    });
    case("vector_embeddings_bytes", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Binary),
            VectorEmbeddingValue::embeddings([vec![1u8, 2], vec![255]]),
        )
    });
    case("vector_embeddings_sbytes", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Int8),
            VectorEmbeddingValue::embeddings([[1i8, -2]]),
        )
    });
    case("vector_embeddings_doubles", |q| {
        q.vector_search(vector(), VectorEmbeddingValue::embeddings([[0.1f64, 2.0]]))
    });
    case("vector_base64", |q| {
        q.vector_search(
            VectorEmbeddingField::base64("Vector"),
            VectorEmbeddingValue::base64("AAAAPwAAoL8="),
        )
    });
    case("vector_base64_many", |q| {
        q.vector_search(
            VectorEmbeddingField::base64("Vector"),
            VectorEmbeddingValue::base64_many(["AAAAPwAAoL8=", "AAAAQAAAAAA="]),
        )
    });
    case("vector_base64_int8", |q| {
        q.vector_search(
            VectorEmbeddingField::base64_quantized("Vector", Int8),
            VectorEmbeddingValue::base64("AQL/"),
        )
    });
    let index_field = || VectorIndexField::new("NameVector");
    case("vector_field_text", |q| {
        q.vector_search(index_field(), "animal")
    });
    case("vector_field_embedding", |q| {
        q.vector_search(index_field(), half())
    });
    case("vector_field_document", |q| {
        q.vector_search(index_field(), VectorTextValue::for_document("users/1"))
    });
    index_case("vector_index", "Users/ByVector", |q| {
        q.vector_search(VectorIndexField::new("Vector"), "animal")
    });
    case("vector_escaped_field", |q| {
        q.vector_search(VectorTextField::new("Full Name"), animal())
    });
    case("vector_boost", |q| {
        q.vector_search(text(), animal()).boost(2.0)
    });
    case("vector_exact_boost", |q| {
        q.vector_search_with(text(), animal(), options().exact(true))
            .boost(0.5)
    });
    case("vector_and_where", |q| {
        q.where_equals("Active", true)
            .and_also()
            .vector_search(text(), animal())
    });
    case("vector_after_where", |q| {
        q.where_equals("Active", true)
            .vector_search(text(), animal())
    });
    case("vector_then_where", |q| {
        q.vector_search(text(), animal())
            .where_equals("Active", true)
    });
    case("vector_not", |q| q.not().vector_search(text(), animal()));
    case("vector_not_then_where", |q| {
        q.not()
            .vector_search(text(), animal())
            .and_also()
            .where_equals("Active", true)
    });
    case("vector_in_subclause", |q| {
        q.open_subclause()
            .vector_search(text(), animal())
            .close_subclause()
    });
    case("vector_two", |q| {
        q.vector_search(text(), "cat").or_else().vector_search_with(
            VectorTextField::new("Tags"),
            "dog",
            options().minimum_similarity(0.5),
        )
    });
    case("vector_select_fields", |q| {
        q.vector_search(text(), animal())
            .select_fields::<NameAndAge>(["Name"])
    });
    case("vector_int8_to_int8", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Int8).target_quantization(Int8),
            VectorEmbeddingValue::embedding([1i8]),
        )
    });
}

#[test]
fn vector_search_errors() {
    let text = || VectorTextField::new("Name");
    // C#'s empty value factory; an empty document id is the Rust way to have no value.
    case("error_vector_no_value", |q| {
        q.vector_search(text(), VectorTextValue::for_document(""))
    });
    case("error_vector_two_tasks", |q| {
        q.vector_search(
            text().using_task("a"),
            VectorTextValue::text_using_task("animal", "b"),
        )
    });
    case("error_vector_text_to_text", |q| {
        q.vector_search(text().target_quantization(Text), "animal")
    });
    case("error_vector_embedding_to_text", |q| {
        q.vector_search(
            VectorEmbeddingField::new("Vector").target_quantization(Text),
            VectorEmbeddingValue::embedding([1f32]),
        )
    });
    case("error_vector_requantize", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Int8).target_quantization(Binary),
            VectorEmbeddingValue::embedding([1i8]),
        )
    });
    case("error_vector_int8_to_single", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Int8).target_quantization(Single),
            VectorEmbeddingValue::embedding([1i8]),
        )
    });
    case("error_vector_stored_text", |q| {
        q.vector_search(
            VectorEmbeddingField::quantized("Vector", Text),
            VectorEmbeddingValue::embedding([1f32]),
        )
    });
    not_representable(
        "error_vector_field_quantization",
        "VectorIndexField has no target_quantization",
    );
}

#[test]
fn vector_quantizer_matches_csharp() {
    let cases: Vec<Value> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/queries/vector_quantizer.json"
    ))
    .unwrap();
    for case in cases {
        let numbers = |key: &str| -> Vec<i64> {
            case[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_i64().unwrap())
                .collect()
        };
        let input: Vec<f32> = numbers("input")
            .into_iter()
            .map(|bits| {
                f32::from_bits(u32::from_ne_bytes(
                    i32::try_from(bits).unwrap().to_ne_bytes(),
                ))
            })
            .collect();
        let int8: Vec<i64> = vector_quantizer::to_int8(&input)
            .into_iter()
            .map(i64::from)
            .collect();
        assert_eq!(int8, numbers("int8"), "{input:?}");
        let int1: Vec<i64> = vector_quantizer::to_int1(&input)
            .into_iter()
            .map(i64::from)
            .collect();
        assert_eq!(int1, numbers("int1"), "{input:?}");
    }
}

// Ported from the Node.js client's VectorQuantizierTest.ts (MIT).
#[test]
fn vector_quantizer_cases_from_the_node_client() {
    assert_eq!(
        vector_quantizer::to_int8(&[0.1, 0.2]),
        [64, 127, -51, -52, 76, 62]
    );
    // All zeros quantize to zeros (C# throws).
    assert_eq!(vector_quantizer::to_int8(&[0.0; 4]), [0; 8]);
    assert_eq!(
        vector_quantizer::to_int8(&[0.5, -1.5, 2.5, -3.5]),
        [18, -54, 91, -127, 0, 0, 96, 64]
    );
    assert_eq!(
        vector_quantizer::to_int1(&[1.0, -2.0, 3.0, -4.0, 5.0, -6.0, 7.0, -8.0, 9.0]),
        [0xAA, 0x80]
    );
    assert_eq!(vector_quantizer::to_int1(&[0.0; 8]), [0xFF]);
    assert_eq!(
        vector_quantizer::to_int1(&[1.0, 2.0, 3.0, 4.0, 5.0]),
        [0xF8]
    );
    assert_eq!(
        vector_quantizer::to_int1(&[-1.0, 2.0, -3.0, 4.0, -5.0, 6.0, -7.0, 8.0]),
        [0x55]
    );
}
