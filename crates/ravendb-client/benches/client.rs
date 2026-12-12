//! Benchmarks of the client's CPU-bound work, without a server: RQL generation, `IndexQuery`
//! hashing, document JSON in and out (with `@metadata`), and session change tracking.
//!
//! Run with `cargo bench -p ravendb-client` (or `-- <filter>` for one group); CONTRIBUTING.md
//! has the details. The store points at an address nothing listens on: none of this sends a
//! request.

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::documents::commands::batches::{
    CommandData, PutCommandData, SingleNodeBatchCommand,
};
use ravendb_client::documents::queries::IndexQuery;
use ravendb_client::http::{RavenCommand, ServerNode};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::hint::black_box;

/// How many entities and documents the session and serialization benchmarks use.
const ENTITIES: usize = 300;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Orders")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    company: String,
    employee: String,
    freight: f64,
    ship_to: Address,
    lines: Vec<OrderLine>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Address {
    city: String,
    country: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct OrderLine {
    product: String,
    quantity: i32,
    price_per_unit: f64,
}

fn order(i: usize) -> Order {
    Order {
        id: None,
        company: format!("companies/{}-A", i % 90),
        employee: format!("employees/{}-A", i % 9),
        freight: i as f64 * 1.25,
        ship_to: Address {
            city: "London".into(),
            country: "UK".into(),
        },
        lines: (0..4)
            .map(|line| OrderLine {
                product: format!("products/{line}-A"),
                quantity: line + 1,
                price_per_unit: 9.5,
            })
            .collect(),
    }
}

/// An order as the server returns it: the entity's JSON with its `@metadata`.
fn order_document(i: usize) -> Value {
    let mut document = serde_json::to_value(order(i)).expect("serializable");
    document["@metadata"] = json!({
        "@collection": "Orders",
        "@change-vector": format!("A:{i}-dbIdAAAAAAAAAAAAAAAAAA"),
        "@id": format!("orders/{i}-A"),
        "@last-modified": "2026-12-11T10:00:00.1234567Z",
        "Raven-Rust-Type": "bench::Order",
    });
    document
}

fn store() -> DocumentStore {
    DocumentStore::builder()
        .urls(["http://127.0.0.1:9"])
        .database("bench")
        .initialize()
        .expect("a store")
}

fn rql_generation(c: &mut Criterion, store: &DocumentStore) {
    c.bench_function("rql/build_query", |b| {
        b.iter(|| {
            let mut session = store.open_session().expect("a session");
            let rql = session
                .query::<Order>()
                .where_equals("Company", black_box("companies/1-A"))
                .and_also()
                .where_greater_than("Freight", black_box(10.0))
                .and_also()
                .open_subclause()
                .search("ShipTo.City", "London Paris")
                .or_else()
                .where_starts_with("Employee", "employees/")
                .close_subclause()
                .include("Company")
                .order_by("Freight")
                .skip(20)
                .take(10)
                .to_string();
            black_box(rql)
        })
    });
}

fn index_query_hash(c: &mut Criterion, store: &DocumentStore) {
    let mut session = store.open_session().expect("a session");
    let query = session
        .query::<Order>()
        .where_equals("Company", "companies/1-A")
        .where_in(
            "Employee",
            ["employees/1-A", "employees/2-A", "employees/3-A"],
        )
        .index_query()
        .expect("an index query");
    c.bench_function("index_query/hash", |b| {
        b.iter(|| black_box(black_box(&query).query_hash()))
    });
    let raw = IndexQuery::new("from Orders where Freight > $min")
        .with_parameter("min", 10)
        .expect("a parameter");
    c.bench_function("index_query/hash_raw", |b| {
        b.iter(|| black_box(black_box(&raw).query_hash()))
    });
}

fn document_json(c: &mut Criterion) {
    let node = ServerNode::new("http://127.0.0.1:9", "bench");
    let conventions = DocumentConventions::default();
    let documents: Vec<Value> = (0..ENTITIES).map(order_document).collect();
    // What the session does for a batch: one PUT per document, written into the request body.
    c.bench_function("documents/serialize_batch", |b| {
        b.iter(|| {
            let commands: Vec<Box<dyn CommandData>> = documents
                .iter()
                .enumerate()
                .map(|(i, document)| {
                    Box::new(
                        PutCommandData::new(format!("orders/{i}-A"), None, document)
                            .expect("a put"),
                    ) as Box<dyn CommandData>
                })
                .collect();
            let command = SingleNodeBatchCommand::new(&conventions, commands);
            black_box(command.create_request(&node).expect("a request"))
        })
    });
    // What a load does: read the response, then turn each document into an entity.
    let ids: Vec<String> = (0..ENTITIES).map(|i| format!("orders/{i}-A")).collect();
    let response =
        serde_json::to_vec(&json!({ "Results": documents, "Includes": {} })).expect("serializable");
    c.bench_function("documents/deserialize_load", |b| {
        b.iter(|| {
            let mut command = GetDocumentsCommand::with_ids(ids.iter()).expect("a command");
            command
                .set_response(Some(black_box(&response)), false)
                .expect("a response");
            let result = command.into_result().expect("a result");
            let orders: Vec<Order> = result
                .results
                .into_iter()
                .map(|document| serde_json::from_value(document).expect("an order"))
                .collect();
            black_box(orders)
        })
    });
}

fn change_tracking(c: &mut Criterion, store: &DocumentStore) {
    let session_with_orders = || {
        let mut session = store.open_session().expect("a session");
        let handles: Vec<_> = (0..ENTITIES)
            .map(|i| {
                session
                    .store_with_id(order(i), format!("orders/{i}-A"))
                    .expect("stored")
            })
            .collect();
        (session, handles)
    };
    c.bench_function("session/store_entities", |b| {
        b.iter(|| black_box(session_with_orders()))
    });
    c.bench_function("session/what_changed", |b| {
        b.iter_batched(
            session_with_orders,
            |(mut session, handles)| {
                let changes = session.advanced().what_changed().expect("changes");
                black_box((changes, handles))
            },
            BatchSize::SmallInput,
        )
    });
    c.bench_function("session/has_changes_after_edits", |b| {
        b.iter_batched(
            session_with_orders,
            |(mut session, handles)| {
                for handle in handles.iter().step_by(10) {
                    handle.modify(|order| order.freight += 1.0);
                }
                black_box(session.advanced().has_changes())
            },
            BatchSize::SmallInput,
        )
    });
}

fn benches(c: &mut Criterion) {
    // Opening a store and sessions needs a Tokio runtime, though nothing here awaits.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let _guard = runtime.enter();
    let store = store();
    rql_generation(c, &store);
    index_query_hash(c, &store);
    document_json(c);
    change_tracking(c, &store);
}

criterion_group!(client, benches);
criterion_main!(client);
