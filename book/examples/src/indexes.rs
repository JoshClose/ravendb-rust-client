//! Samples for the "Indexes" page (`book/src/querying/indexes.md`).

// ANCHOR: task
use ravendb_client::documents::indexes::{
    FieldIndexing, FieldStorage, IndexCreationTask, IndexDefinition,
};
use ravendb_client::prelude::*;

/// Employees by first and last name, with the last name searchable and stored.
pub struct EmployeesByName;

impl IndexCreationTask for EmployeesByName {
    fn index_name(&self) -> String {
        "Employees/ByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from e in docs.Employees select new { e.FirstName, e.LastName }")
            .index("LastName", FieldIndexing::Search)
            .store("LastName", FieldStorage::Yes)
            .build()
    }
}
// ANCHOR_END: task

// ANCHOR: execute
/// Deploys the index to the store's default database, then to `other_database`.
pub async fn deploy(store: &DocumentStore, other_database: &str) -> Result<()> {
    EmployeesByName.execute(store).await?;
    // The same, through the store; `database` picks another database.
    store
        .execute_index(&EmployeesByName)
        .database(other_database)
        .await?;
    Ok(())
}
// ANCHOR_END: execute

// ANCHOR: map_reduce
/// The number of orders per company, written to `OrderCounts` documents as well.
pub struct OrdersByCompany;

impl IndexCreationTask for OrdersByCompany {
    fn index_name(&self) -> String {
        "Orders/ByCompany".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from o in docs.Orders select new { o.Company, Count = 1 }")
            .reduce(
                "from r in results group r by r.Company into g \
                 select new { Company = g.Key, Count = g.Sum(x => x.Count) }",
            )
            .output_reduce_to_collection("OrderCounts")
            .build()
    }
}
// ANCHOR_END: map_reduce

// ANCHOR: multi_map
/// One index over two collections: every map must produce the same fields.
pub struct PeopleByName;

impl IndexCreationTask for PeopleByName {
    fn index_name(&self) -> String {
        "People/ByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from e in docs.Employees select new { Name = e.FirstName + \" \" + e.LastName }")
            .map("from c in docs.Companies select new { Name = c.Name }")
            .index("Name", FieldIndexing::Search)
            .build()
    }
}
// ANCHOR_END: multi_map

// ANCHOR: javascript
use ravendb_client::documents::indexes::IndexPriority;

/// A JavaScript index, with a priority set by the task.
pub struct CompaniesByCountry;

impl IndexCreationTask for CompaniesByCountry {
    fn index_name(&self) -> String {
        "Companies/ByCountry".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("map('Companies', c => ({ Country: c.Address.Country }))")
            .build()
    }

    fn priority(&self) -> Option<IndexPriority> {
        Some(IndexPriority::High)
    }
}
// ANCHOR_END: javascript

// ANCHOR: counters
use ravendb_client::documents::indexes::{IndexDefinitionBuilder, counters, time_series};

/// Indexes the `Likes` counter and the `HeartRate` time series of `Employees`.
pub fn counters_and_time_series() -> Result<Vec<IndexDefinition>> {
    let likes = counters::query_source(Some("Employees"), Some("Likes"))?;
    let heart_rate = time_series::query_source(Some("Employees"), Some("HeartRate"))?;
    Ok(vec![
        IndexDefinitionBuilder::for_counters("Employees/ByLikes")
            .map(format!(
                "from c in {likes} select new {{ Likes = c.Value, Employee = c.DocumentId }}"
            ))
            .build()?,
        IndexDefinitionBuilder::for_time_series("Employees/ByHeartRate")
            .map(format!(
                "from ts in {heart_rate} from entry in ts.Entries \
                 select new {{ Beat = entry.Values[0], entry.Timestamp }}"
            ))
            .build()?,
    ])
}
// ANCHOR_END: counters

// ANCHOR: create_indexes
use ravendb_client::documents::indexes::IndexCreation;

/// Deploys every index of the application in one request.
pub async fn deploy_all(store: &DocumentStore) -> Result<()> {
    let result = IndexCreation::create_indexes(
        store,
        &[
            &EmployeesByName,
            &OrdersByCompany,
            &PeopleByName,
            &CompaniesByCountry,
        ],
    )
    .await;
    if let Err(error @ Error::IndexCompilation { .. }) = &result {
        // Nothing was deployed; the message names the index that didn't compile.
        eprintln!("{error}");
    }
    result
}
// ANCHOR_END: create_indexes

// ANCHOR: vector
use ravendb_client::documents::indexes::SearchEngineType;
use ravendb_client::documents::indexes::vector::{VectorEmbeddingType, VectorOptionsFactory};

/// Products by the embedding of their description, stored quantized to 8-bit integers.
pub struct ProductsByEmbedding;

impl IndexCreationTask for ProductsByEmbedding {
    fn index_name(&self) -> String {
        "Products/ByEmbedding".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from p in docs.Products select new { Embedding = CreateVector(p.Embedding) }")
            .vector(
                "Embedding",
                VectorOptionsFactory::new()
                    .source_embedding(VectorEmbeddingType::Single)
                    .destination_embedding(VectorEmbeddingType::Int8)?
                    .dimensions(Some(3)),
            )
            .build()
    }

    fn search_engine_type(&self) -> Option<SearchEngineType> {
        Some(SearchEngineType::Corax)
    }
}
// ANCHOR_END: vector

// ANCHOR: schema
use ravendb_client::documents::indexes::IndexSchemaDefinitions;

/// Indexes the schema violations of each employee.
pub fn employee_schema_errors() -> Result<IndexDefinition> {
    let mut definition = IndexDefinition::builder("Employees/SchemaErrors")
        .map("from e in docs.Employees select new { Errors = Schema.GetErrorsFor(e) }")
        .store("Errors", FieldStorage::Yes)
        .build()?;
    definition.schema_definitions = Some(IndexSchemaDefinitions::from([(
        "Employees",
        r#"{"required":["FirstName","LastName"]}"#,
    )]));
    Ok(definition)
}
// ANCHOR_END: schema

// ANCHOR: put_indexes
use ravendb_client::documents::operations::indexes::{GetIndexOperation, PutIndexesOperation};

/// Puts definitions without a task, then reads one back.
pub async fn put_definitions(store: &DocumentStore) -> Result<()> {
    let results = store
        .maintenance()
        .send(PutIndexesOperation::new(counters_and_time_series()?))
        .await?;
    for result in &results {
        println!(
            "{:?} at raft index {}",
            result.index, result.raft_command_index
        );
    }

    let definition = store
        .maintenance()
        .send(GetIndexOperation::new("Employees/ByLikes"))
        .await?
        .expect("the index was just put");
    println!(
        "{} reads from {:?}",
        definition.name,
        definition.source_type()?
    );
    Ok(())
}
// ANCHOR_END: put_indexes

// ANCHOR: statistics
use ravendb_client::documents::operations::indexes::{
    GetIndexStatisticsOperation, GetIndexingStatusOperation, GetTermsOperation,
};

/// Whether the index has processed every document written so far.
pub async fn is_up_to_date(store: &DocumentStore) -> Result<bool> {
    let maintenance = store.maintenance();
    let stats = maintenance
        .send(GetIndexStatisticsOperation::new("Employees/ByName"))
        .await?;
    println!("{} entries, state {}", stats.entries_count, stats.state);

    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    println!("indexing is {}", status.status);
    Ok(!stats.is_stale)
}

/// The last names the index holds, as the analyzer stored them.
pub async fn indexed_last_names(store: &DocumentStore) -> Result<Vec<String>> {
    store
        .maintenance()
        .send(GetTermsOperation::new("Employees/ByName", "LastName").page_size(100))
        .await
}
// ANCHOR_END: statistics

// ANCHOR: manage
use ravendb_client::documents::indexes::IndexLockMode;
use ravendb_client::documents::operations::indexes::{
    DeleteIndexOperation, DisableIndexOperation, EnableIndexOperation, ResetIndexOperation,
    SetIndexesLockOperation, SetIndexesPriorityOperation, StartIndexingOperation,
    StopIndexingOperation,
};

/// Walks an index through the management operations.
pub async fn manage(store: &DocumentStore) -> Result<()> {
    let maintenance = store.maintenance();
    let name = "Employees/ByName";

    maintenance.send(StopIndexingOperation::new()).await?;
    maintenance.send(StartIndexingOperation::new()).await?;

    maintenance.send(DisableIndexOperation::new(name)).await?;
    maintenance.send(EnableIndexOperation::new(name)).await?;

    maintenance
        .send(SetIndexesLockOperation::new(
            name,
            IndexLockMode::LockedIgnore,
        ))
        .await?;
    maintenance
        .send(SetIndexesPriorityOperation::for_indexes(
            [name, "People/ByName"],
            IndexPriority::Low,
        ))
        .await?;

    maintenance.send(ResetIndexOperation::new(name)).await?;
    maintenance.send(DeleteIndexOperation::new(name)).await?;
    Ok(())
}
// ANCHOR_END: manage

// ANCHOR: errors
use ravendb_client::documents::operations::indexes::{
    DeleteIndexErrorsOperation, GetIndexErrorsOperation,
};

/// Prints the indexing errors of every index, then clears them.
pub async fn report_errors(store: &DocumentStore) -> Result<usize> {
    let maintenance = store.maintenance();
    let mut count = 0;
    for index in maintenance.send(GetIndexErrorsOperation::new()).await? {
        for error in &index.errors {
            println!("{:?}: {error}", index.name);
            count += 1;
        }
    }
    maintenance.send(DeleteIndexErrorsOperation::new()).await?;
    Ok(count)
}
// ANCHOR_END: errors

// ANCHOR: has_changed
use ravendb_client::documents::operations::indexes::IndexHasChangedOperation;

/// Whether deploying the task would change the index on the server.
pub async fn needs_deploy(store: &DocumentStore) -> Result<bool> {
    let definition = EmployeesByName.create_index_definition(store.conventions())?;
    store
        .maintenance()
        .send(IndexHasChangedOperation::new(definition))
        .await
}
// ANCHOR_END: has_changed

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::batches::{
        CommandData, CountersBatchCommandData, PutCommandData, SingleNodeBatchCommand,
    };
    use ravendb_client::documents::indexes::IndexType;
    use ravendb_client::documents::operations::counters::CounterOperation;
    use serde_json::json;

    #[test]
    fn definitions_build_without_a_server() -> Result<()> {
        let conventions = DocumentConventions::default();
        let definition = OrdersByCompany.create_index_definition(&conventions)?;
        assert_eq!(definition.index_type()?, IndexType::MapReduce);
        let definition = CompaniesByCountry.create_index_definition(&conventions)?;
        assert_eq!(definition.index_type()?, IndexType::JavaScriptMap);
        assert_eq!(counters_and_time_series()?.len(), 2);
        let definition = ProductsByEmbedding.create_index_definition(&conventions)?;
        assert!(definition.fields["Embedding"].vector.is_some());
        assert!(employee_schema_errors()?.schema_definitions.is_some());
        // A definition needs a map.
        assert!(IndexDefinition::builder("Empty").build().is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let other = ravendb_test_driver::database().await?;
        let store = db.store()?;

        let documents: Vec<Box<dyn CommandData>> = vec![
            Box::new(PutCommandData::new(
                "employees/1",
                None,
                &json!({ "FirstName": "Anne", "LastName": "Dodsworth",
                         "@metadata": { "@collection": "Employees" } }),
            )?),
            Box::new(PutCommandData::new(
                "companies/1",
                None,
                &json!({ "Name": "Alfreds", "Address": { "Country": "Germany" },
                         "@metadata": { "@collection": "Companies" } }),
            )?),
            Box::new(PutCommandData::new(
                "orders/1",
                None,
                &json!({ "Company": "companies/1", "@metadata": { "@collection": "Orders" } }),
            )?),
            Box::new(CountersBatchCommandData::new(
                "employees/1",
                vec![CounterOperation::increment("Likes", 3)],
            )?),
        ];
        let mut batch = SingleNodeBatchCommand::new(store.conventions(), documents);
        store
            .request_executor(None)?
            .execute(&mut batch, None)
            .await?;

        deploy(&store, other.name()).await?;
        deploy_all(&store).await?;
        put_definitions(&store).await?;
        ProductsByEmbedding.execute(&store).await?;
        store
            .maintenance()
            .send(PutIndexesOperation::new([employee_schema_errors()?]))
            .await?;
        while !is_up_to_date(&store).await? {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(indexed_last_names(&store).await?, ["dodsworth"]);
        assert!(!needs_deploy(&store).await?);
        assert_eq!(report_errors(&store).await?, 0);
        manage(&store).await?;
        assert!(needs_deploy(&store).await?);

        store.close().await;
        db.delete().await?;
        other.delete().await?;
        Ok(())
    }
}
