//! Sorters and analyzers of one database (`PutSortersOperation`, `DeleteSorterOperation`,
//! `PutAnalyzersOperation`, `DeleteAnalyzerOperation`) used by queries and indexes. Ported
//! from the Node.js client's test/Ported/Issues/RavenDB_8355.ts and RavenDB_14939.ts (MIT).
//!
//! Custom sorters and analyzers are Lucene code, so the queries and the index use Lucene (a
//! 7.2 server defaults to Corax).

use super::common::*;
use ravendb_client::documents::indexes::analysis::AnalyzerDefinition;
use ravendb_client::documents::indexes::{
    FieldIndexing, IndexDefinition, IndexErrors, SearchEngineType,
};
use ravendb_client::documents::operations::analyzers::{
    DeleteAnalyzerOperation, PutAnalyzersOperation,
};
use ravendb_client::documents::operations::indexes::{
    GetIndexErrorsOperation, PutIndexesOperation, ResetIndexOperation,
};
use ravendb_client::documents::operations::sorters::{DeleteSorterOperation, PutSortersOperation};
use ravendb_client::documents::queries::sorting::SorterDefinition;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct Customer {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

/// Port of the Node.js test's `RavenDB_16328_Analyzer` (an ASCII-folding analyzer).
const ANALYZER_CODE: &str = "using System.IO;
using Lucene.Net.Analysis;
using Lucene.Net.Analysis.Standard;

namespace SlowTests.Data.RavenDB_14939
{
    public class MyAnalyzer : StandardAnalyzer
    {
        public MyAnalyzer()
            : base(Lucene.Net.Util.Version.LUCENE_30)
        {
        }

        public override TokenStream TokenStream(string fieldName, TextReader reader)
        {
            return new ASCIIFoldingFilter(base.TokenStream(fieldName, reader));
        }
    }
}
";

/// The Node.js test's `sorterCode` (`RavenDB_8355`).
const SORTER_CODE: &str = "using System;
using System.Collections.Generic;
using Lucene.Net.Index;
using Lucene.Net.Search;
using Lucene.Net.Store;

namespace SlowTests.Data.RavenDB_8355
{
    public class MySorter : FieldComparator
    {
        private readonly string _args;

        public MySorter(string fieldName, int numHits, int sortPos, bool reversed, List<string> diagnostics)
        {
            _args = $\"{fieldName}:{numHits}:{sortPos}:{reversed}\";
        }

        public override int Compare(int slot1, int slot2)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override void SetBottom(int slot)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override int CompareBottom(int doc, IState state)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override void Copy(int slot, int doc, IState state)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override void SetNextReader(IndexReader reader, int docBase, IState state)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override IComparable this[int slot] => throw new InvalidOperationException($\"Catch me: {_args}\");
    }
}
";

/// `Companies/ByName`: the companies' names, in a Lucene index (custom sorters are Lucene
/// code).
async fn put_companies_by_name(store: &DocumentStore) -> TestResult {
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "Companies/ByName",
        )
        .map("from c in docs.Companies select new { c.name }")
        .search_engine_type(SearchEngineType::Lucene)
        .build()?]))
        .await?;
    Ok(())
}

async fn store_companies(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    for name in ["C1", "C2"] {
        session
            .store(Company {
                id: None,
                name: name.to_owned(),
            })
            .await?;
    }
    session.save_changes().await?;
    wait_for_indexing(store).await?;
    Ok(())
}

/// Port of `canUseSorterInternal`: each way of ordering by the sorter fails with a message
/// that contains `ascending` or `descending`.
async fn assert_sorter_fails(
    store: &DocumentStore,
    ascending: &str,
    descending: &str,
) -> TestResult {
    let mut session = store.open_session()?;
    let cases = [
        ("raw ascending", ascending),
        ("query ascending", ascending),
        ("raw descending", descending),
        ("query descending", descending),
    ];
    for (case, expected) in cases {
        let result = match case {
            "raw ascending" => session
                .raw_query::<Company>(
                    "from index 'Companies/ByName' order by custom(name, 'MySorter')",
                )
                .await
                .map(drop),
            "query ascending" => session
                .query_index::<Company>("Companies/ByName")
                .order_by_sorter("name", "MySorter")
                .await
                .map(drop),
            "raw descending" => session
                .raw_query::<Company>(
                    "from index 'Companies/ByName' order by custom(name, 'MySorter') desc",
                )
                .await
                .map(drop),
            _ => session
                .query_index::<Company>("Companies/ByName")
                .order_by_descending_sorter("name", "MySorter")
                .await
                .map(drop),
        };
        let error = result.expect_err(case);
        assert!(error.to_string().contains(expected), "{case}: {error}");
    }
    Ok(())
}

// --- RavenDB_8355.ts --------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_custom_sorter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store
        .maintenance()
        .send(PutSortersOperation::new([SorterDefinition::new(
            "MySorter",
            SORTER_CODE,
        )])?)
        .await?;
    put_companies_by_name(&store).await?;
    store_companies(&store).await?;
    assert_sorter_fails(
        &store,
        "Catch me: name:2:0:False",
        "Catch me: name:2:0:True",
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_custom_sorter_with_operations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    put_companies_by_name(&store).await?;
    store_companies(&store).await?;
    let missing = "There is no sorter with 'MySorter' name";
    assert_sorter_fails(&store, missing, missing).await?;

    let put =
        |name: &str, code: &str| PutSortersOperation::new([SorterDefinition::new(name, code)]);
    store
        .maintenance()
        .send(put("MySorter", SORTER_CODE)?)
        .await?;
    // The same sorter again.
    store
        .maintenance()
        .send(put("MySorter", SORTER_CODE)?)
        .await?;
    assert_sorter_fails(
        &store,
        "Catch me: name:2:0:False",
        "Catch me: name:2:0:True",
    )
    .await?;

    // An update.
    let new_code = SORTER_CODE.replace("Catch me", "Catch me 2");
    store
        .maintenance()
        .send(put("MySorter", &new_code)?)
        .await?;
    // The class name must match the sorter name.
    let error = store
        .maintenance()
        .send(put("MySorter_OtherName", SORTER_CODE)?)
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::SorterCompilation { .. }),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains("Could not find type 'MySorter_OtherName' in given assembly."),
        "{error}"
    );
    assert_sorter_fails(
        &store,
        "Catch me 2: name:2:0:False",
        "Catch me 2: name:2:0:True",
    )
    .await?;

    store
        .maintenance()
        .send(DeleteSorterOperation::new("MySorter"))
        .await?;
    assert_sorter_fails(&store, missing, missing).await
}

// --- RavenDB_14939.ts -------------------------------------------------------------------------

/// The `MyIndex` of RavenDB_14939.ts: the customers' names, searched with the analyzer.
fn my_index(analyzer: &str) -> Result<PutIndexesOperation> {
    Ok(PutIndexesOperation::new([IndexDefinition::builder(
        "MyIndex",
    )
    .map("from c in docs.Customers select new { c.name }")
    .index("name", FieldIndexing::Search)
    .analyze("name", analyzer)
    .search_engine_type(SearchEngineType::Lucene)
    .build()?]))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_custom_analyzer_with_operations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let analyzer = db.name().to_owned();

    let error = store
        .maintenance()
        .send(my_index(&analyzer)?)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::IndexCompilation { .. }), "{error:?}");
    assert!(
        error.to_string().contains(&format!(
            "Cannot find analyzer type '{analyzer}' for field: name"
        )),
        "{error}"
    );

    store
        .maintenance()
        .send(PutAnalyzersOperation::new([AnalyzerDefinition::new(
            &analyzer,
            ANALYZER_CODE.replace("MyAnalyzer", &analyzer),
        )])?)
        .await?;
    store.maintenance().send(my_index(&analyzer)?).await?;
    {
        let mut session = store.open_session()?;
        for name in ["Rogério", "Rogerio", "Paulo Rogerio", "Paulo Rogério"] {
            session
                .store(Customer {
                    id: None,
                    name: name.to_owned(),
                })
                .await?;
        }
        session.save_changes().await?;
    }
    wait_for_indexing(&store).await?;
    {
        let mut session = store.open_session()?;
        let count = session
            .query_index::<Customer>("MyIndex")
            .no_caching()
            .search("name", "Rogério*")
            .count()
            .await?;
        assert_eq!(count, 4);
    }

    store
        .maintenance()
        .send(DeleteAnalyzerOperation::new(&analyzer))
        .await?;
    store
        .maintenance()
        .send(ResetIndexOperation::new("MyIndex"))
        .await?;
    // Re-indexing fails without the analyzer.
    let deadline = Instant::now() + Duration::from_secs(10);
    let errors: Vec<IndexErrors> = loop {
        let errors = store
            .maintenance()
            .send(GetIndexErrorsOperation::for_indexes(["MyIndex"]))
            .await?;
        if errors.iter().any(|e| !e.errors.is_empty()) || Instant::now() > deadline {
            break errors;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].errors.len(), 1);
    assert!(
        errors[0].errors[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains(&format!(
                "Cannot find analyzer type '{analyzer}' for field: name"
            )),
        "{:?}",
        errors[0].errors[0]
    );
    Ok(())
}
