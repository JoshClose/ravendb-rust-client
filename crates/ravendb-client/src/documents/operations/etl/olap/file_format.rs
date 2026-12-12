//! Port of `Raven.Client/Documents/Operations/ETL/OLAP/OlapFileFormat.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `OlapEtlFileFormat`: the format of the files OLAP ETL writes.
    pub enum OlapEtlFileFormat {
        /// `Parquet`.
        Parquet,
    }
}
