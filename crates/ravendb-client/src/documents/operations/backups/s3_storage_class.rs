//! Port of `Raven.Client/Documents/Operations/Backups/S3StorageClass.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `S3StorageClass`: the storage class of the objects a backup uploads to S3.
    pub enum S3StorageClass {
        /// `DeepArchive`: S3 Glacier Deep Archive, for long-term archives.
        DeepArchive,
        /// `Glacier`: S3 Glacier Flexible Retrieval.
        Glacier,
        /// `GlacierInstantRetrieval`.
        GlacierInstantRetrieval,
        /// `IntelligentTiering`: moves objects between tiers by access pattern.
        IntelligentTiering,
        /// `OneZoneInfrequentAccess`: infrequent access, in one availability zone.
        OneZoneInfrequentAccess,
        /// `ReducedRedundancy`.
        ReducedRedundancy,
        /// `Standard`: S3's default.
        Standard,
        /// `StandardInfrequentAccess`.
        StandardInfrequentAccess,
        /// `ExpressOneZone`.
        ExpressOneZone,
    }
}
