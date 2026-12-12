//! Port of `Raven.Client/Documents/Operations/ETL/EtlType.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `EtlType`: the target of an ETL task.
    pub enum EtlType {
        /// `Raven`: another RavenDB database.
        Raven,
        /// `Sql`: a relational database.
        Sql,
        /// `Olap`: Parquet files in a folder or cloud storage.
        Olap,
        /// `ElasticSearch`.
        ElasticSearch,
        /// `Queue`: Kafka, RabbitMQ, Azure Queue Storage, Amazon SQS or Azure Service Bus.
        Queue,
        /// `Snowflake`.
        Snowflake,
        /// `EmbeddingsGeneration`: an AI task that generates embeddings
        /// ([`EmbeddingsGenerationConfiguration`](crate::documents::operations::ai::EmbeddingsGenerationConfiguration)).
        EmbeddingsGeneration,
        /// `GenAi`: an AI task that processes documents with a chat model
        /// ([`GenAiConfiguration`](crate::documents::operations::ai::GenAiConfiguration)).
        GenAi,
    }
}
