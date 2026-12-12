//! Vector search (RavenDB 7.2): ported from the Java client's `VectorSearchTest.java` (MIT),
//! plus searches by embedding, by document and with quantized embeddings run against the
//! server, and embeddings stored and searched as `RavenVector`s. The RQL of every field and
//! value kind is checked by the fixture tests.

use crate::common::{TestResult, database};
use ravendb_client::documents::RavenVector;
use ravendb_client::documents::indexes::vector::VectorEmbeddingType;
use ravendb_client::documents::queries::vector::{
    VectorEmbeddingField, VectorEmbeddingValue, VectorSearchOptions, VectorTextField,
    VectorTextValue, vector_quantizer,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

/// `User` of `VectorSearchTest.java`, with an `Int8` copy of the embedding.
#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    name: String,
    embedding: Vec<f32>,
    #[serde(default)]
    embedding_int8: Vec<i8>,
}

const USERS: [(&str, [f32; 3]); 7] = [
    ("John", [0.1, 0.2, 0.3]),
    ("Alice", [0.15, 0.25, 0.35]),
    ("Bob", [0.4, 0.5, 0.6]),
    ("Charlie", [0.9, 1.1, 2.0]),
    ("Diana", [3.0, 2.5, 4.0]),
    ("Eve", [5.2, 6.0, 7.1]),
    ("Frank", [8.0, 9.3, 10.0]),
];

async fn store_users(store: &DocumentStore) -> Result<()> {
    let mut session = store.open_session()?;
    for (i, (name, embedding)) in USERS.iter().enumerate() {
        session.store_with_id(
            User {
                id: None,
                name: (*name).to_owned(),
                embedding: embedding.to_vec(),
                embedding_int8: vector_quantizer::to_int8(embedding),
            },
            format!("users/{}", i + 1),
        )?;
    }
    session.save_changes().await
}

// Port of VectorSearchTest.java shouldReturnDocsWithVectorSearchAPI (the server's built-in
// model turns the names into embeddings)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_documents_for_a_text_search() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store).await?;
    let mut session = store.open_session()?;
    let results = session
        .query::<User>()
        .vector_search(VectorTextField::new("Name"), "Ali")
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(results.len(), 7);
    Ok(())
}

// Port of VectorSearchTest.java shouldReturnDocsWithVectorSearchAsRQL
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_documents_for_a_raw_vector_query() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store).await?;
    let mut session = store.open_session()?;
    let results = session
        .raw_query::<serde_json::Value>(
            "from Users as u where vector.search(u.Embedding, $p0) select u.Name",
        )
        .add_parameter("p0", [0.1f32, 0.2, 0.25])
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(results.len(), 7);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn finds_the_closest_embeddings() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store).await?;
    let mut session = store.open_session()?;
    // The floats go as Base64; the closest embedding comes first.
    let results = session
        .query::<User>()
        .vector_search(
            VectorEmbeddingField::new("Embedding"),
            VectorEmbeddingValue::embedding([0.1f32, 0.2, 0.3]),
        )
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(
        results.first().map(|u| u.read().name.clone()).as_deref(),
        Some("John")
    );

    // Exact search with a high minimum similarity keeps the identical one only.
    let results = session
        .query::<User>()
        .vector_search_with(
            VectorEmbeddingField::new("Embedding"),
            vec![0.1f32, 0.2, 0.3],
            VectorSearchOptions::new()
                .minimum_similarity(0.999)
                .exact(true),
        )
        .await?;
    let names: Vec<String> = results.iter().map(|u| u.read().name.clone()).collect();
    assert_eq!(names, ["John"]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn finds_documents_similar_to_a_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store).await?;
    let mut session = store.open_session()?;
    let query = session.query::<User>().vector_search(
        VectorTextField::new("Name"),
        VectorTextValue::for_document("users/1"),
    );
    assert!(
        query
            .index_query()?
            .query
            .contains("vector.search(embedding.text(Name), embedding.forDoc($p0))")
    );
    let results = query.wait_for_non_stale_results(None).await?;
    assert!(results.iter().any(|u| u.read().name == "John"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn searches_quantized_embeddings() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store).await?;
    let mut session = store.open_session()?;
    // Embeddings quantized by the client, compared as Int8.
    let results = session
        .query::<User>()
        .vector_search(
            VectorEmbeddingField::quantized("EmbeddingInt8", VectorEmbeddingType::Int8),
            VectorEmbeddingValue::embedding(vector_quantizer::to_int8(&[0.1, 0.2, 0.3])),
        )
        .wait_for_non_stale_results(None)
        .await?;
    assert!(!results.is_empty());
    // Single embeddings quantized by the server for the comparison.
    let results = session
        .query::<User>()
        .vector_search(
            VectorEmbeddingField::new("Embedding").target_quantization(VectorEmbeddingType::Int8),
            vec![0.1f32, 0.2, 0.3],
        )
        .wait_for_non_stale_results(None)
        .await?;
    assert!(!results.is_empty());
    Ok(())
}

/// A document whose embedding is stored as a `RavenVector` (`{"@vector": [...]}`).
#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Movie {
    #[serde(default)]
    id: Option<String>,
    title: String,
    embedding: RavenVector<f32>,
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stores_and_searches_raven_vectors() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for (i, (name, embedding)) in USERS.iter().enumerate() {
            session.store_with_id(
                Movie {
                    id: None,
                    title: (*name).to_owned(),
                    embedding: RavenVector::from(embedding.to_vec()),
                },
                format!("movies/{}", i + 1),
            )?;
        }
        session.save_changes().await?;
    }

    // Loaded back as the same vector.
    let mut session = store.open_session()?;
    let movie = session.load::<Movie>("movies/4").await?.expect("stored");
    assert_eq!(
        movie.read().embedding,
        RavenVector::from(vec![0.9f32, 1.1, 2.0])
    );

    // Searched with a RavenVector value, closest first.
    let results = session
        .query::<Movie>()
        .vector_search(
            VectorEmbeddingField::new("Embedding"),
            RavenVector::from(vec![0.9f32, 1.1, 2.0]),
        )
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(
        results.first().map(|m| m.read().title.clone()).as_deref(),
        Some("Charlie")
    );
    Ok(())
}
