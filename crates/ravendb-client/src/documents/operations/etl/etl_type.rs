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
        /// `Queue`: Kafka, RabbitMQ or Azure Queue Storage.
        Queue,
    }
}
