//! The index enums of `Raven.Client.Documents.Indexes`: ports of `IndexLockMode.cs`,
//! `IndexPriority.cs`, `IndexState.cs`, `IndexType.cs` (with `IndexTypeExtensions`),
//! `IndexSourceType.cs`, `IndexRunningStatus.cs`, `SearchEngineType.cs`,
//! `AggregationOperation.cs`, `GroupByArrayBehavior.cs`, `LuceneIndexInputType.cs`,
//! `RangeType.cs`, and `IndexDeploymentMode` and `IndexResetMode` from `IndexDefinition.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `IndexLockMode`: whether changes to an index definition are applied.
    pub enum IndexLockMode {
        /// `Unlock`: every change to the definition is applied.
        Unlock,
        /// `LockedIgnore`: changes are ignored (the server only logs them).
        LockedIgnore,
        /// `LockedError`: changes fail.
        LockedError,
    }
}

server_enum! {
    /// Port of `IndexPriority`.
    pub enum IndexPriority {
        /// `Low`.
        Low,
        /// `Normal`.
        Normal,
        /// `High`.
        High,
    }
}

server_enum! {
    /// Port of `IndexState`.
    pub enum IndexState {
        /// `Normal`.
        Normal,
        /// `Disabled`: the index doesn't index and can't be queried.
        Disabled,
        /// `Idle`: the index wasn't queried for a while and indexes less often.
        Idle,
        /// `Error`: the index failed too often and was marked as errored.
        Error,
    }
}

server_enum! {
    /// Port of `IndexType`.
    pub enum IndexType {
        /// `None`: not detected yet.
        None,
        /// `AutoMap`: an auto index created by a dynamic query.
        AutoMap,
        /// `AutoMapReduce`: an auto map-reduce index created by a dynamic `group by` query.
        AutoMapReduce,
        /// `Map`: a static index with C# maps.
        Map,
        /// `MapReduce`: a static map-reduce index with C# maps.
        MapReduce,
        /// `Faulty`: an index the server couldn't load.
        Faulty,
        /// `JavaScriptMap`: a static index with JavaScript maps.
        JavaScriptMap,
        /// `JavaScriptMapReduce`: a static map-reduce index with JavaScript maps.
        JavaScriptMapReduce,
    }
}

/// Port of `IndexTypeExtensions`.
impl IndexType {
    /// Port of `IsMap`: `Map`, `AutoMap` or `JavaScriptMap`.
    pub fn is_map(&self) -> bool {
        matches!(self, Self::Map | Self::AutoMap | Self::JavaScriptMap)
    }

    /// Port of `IsMapReduce`: a static or auto map-reduce index.
    pub fn is_map_reduce(&self) -> bool {
        self.is_static_map_reduce() || self.is_auto_map_reduce()
    }

    /// Port of `IsStaticMapReduce`: `MapReduce` or `JavaScriptMapReduce`.
    pub fn is_static_map_reduce(&self) -> bool {
        matches!(self, Self::MapReduce | Self::JavaScriptMapReduce)
    }

    /// Port of `IsAutoMapReduce`.
    pub fn is_auto_map_reduce(&self) -> bool {
        matches!(self, Self::AutoMapReduce)
    }

    /// Port of `IsAuto`: `AutoMap` or `AutoMapReduce`.
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::AutoMap | Self::AutoMapReduce)
    }

    /// Port of `IsStatic`: `Map`, `MapReduce`, `JavaScriptMap` or `JavaScriptMapReduce`.
    pub fn is_static(&self) -> bool {
        matches!(
            self,
            Self::Map | Self::MapReduce | Self::JavaScriptMap | Self::JavaScriptMapReduce
        )
    }

    /// Port of `IsJavaScript`: `JavaScriptMap` or `JavaScriptMapReduce`.
    pub fn is_javascript(&self) -> bool {
        matches!(self, Self::JavaScriptMap | Self::JavaScriptMapReduce)
    }
}

server_enum! {
    /// Port of `IndexSourceType`: what an index reads.
    pub enum IndexSourceType {
        /// `None`: not detected yet.
        None,
        /// `Documents`.
        Documents,
        /// `TimeSeries`.
        TimeSeries,
        /// `Counters`.
        Counters,
    }
}

server_enum! {
    /// Port of `IndexRunningStatus`.
    pub enum IndexRunningStatus {
        /// `Running`.
        Running,
        /// `Paused`.
        Paused,
        /// `Disabled`.
        Disabled,
        /// `Pending`: a rolling index waiting for its turn on this node.
        Pending,
    }
}

server_enum! {
    /// Port of `SearchEngineType`: the engine that stores an index.
    pub enum SearchEngineType {
        /// `None`.
        None,
        /// `Corax`.
        Corax,
        /// `Lucene`.
        Lucene,
    }
}

server_enum! {
    /// Port of `AggregationOperation`: how an auto map-reduce index aggregates a field.
    pub enum AggregationOperation {
        /// `None`.
        None,
        /// `Count`.
        Count,
        /// `Sum`.
        Sum,
    }
}

server_enum! {
    /// Port of `GroupByArrayBehavior`: how an auto map-reduce index groups by an array.
    pub enum GroupByArrayBehavior {
        /// `NotApplicable`.
        NotApplicable,
        /// `ByContent`: by the whole array.
        ByContent,
        /// `ByIndividualValues`: by each value of the array.
        ByIndividualValues,
    }
}

server_enum! {
    /// Port of `LuceneIndexInputType`.
    pub enum LuceneIndexInputType {
        /// `Standard`.
        Standard,
        /// `Buffered`.
        Buffered,
    }
}

server_enum! {
    /// Port of `RangeType`: the numeric type of a range field (`_L_Range`, `_D_Range`).
    pub enum RangeType {
        /// `None`.
        None,
        /// `Long`.
        Long,
        /// `Double`.
        Double,
    }
}

server_enum! {
    /// Port of `IndexDeploymentMode`: how a changed index is deployed to the nodes.
    pub enum IndexDeploymentMode {
        /// `Parallel`: every node builds the new index at once.
        Parallel,
        /// `Rolling`: one node at a time.
        Rolling,
    }
}

server_enum! {
    /// Port of `IndexResetMode`: how [`ResetIndexOperation`](crate::documents::operations::indexes::ResetIndexOperation)
    /// rebuilds an index.
    pub enum IndexResetMode {
        /// `InPlace`: the index is emptied and rebuilt in place.
        InPlace,
        /// `SideBySide`: a new copy is built next to the old one, which keeps serving
        /// queries until the copy catches up.
        SideBySide,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_names_like_csharp() {
        assert_eq!(
            serde_json::to_string(&IndexLockMode::LockedIgnore).unwrap(),
            r#""LockedIgnore""#
        );
        assert_eq!(
            serde_json::from_str::<IndexType>(r#""JavaScriptMapReduce""#).unwrap(),
            IndexType::JavaScriptMapReduce
        );
        assert_eq!(
            serde_json::from_str::<IndexState>(r#""Later""#).unwrap(),
            IndexState::Unknown("Later".into())
        );
        assert_eq!(IndexPriority::default(), IndexPriority::Low);
        assert_eq!(IndexSourceType::default(), IndexSourceType::None);
        assert_eq!(IndexResetMode::SideBySide.to_string(), "SideBySide");
    }

    #[test]
    fn index_type_extensions() {
        assert!(IndexType::JavaScriptMap.is_map());
        assert!(IndexType::AutoMap.is_map());
        assert!(!IndexType::MapReduce.is_map());
        assert!(IndexType::AutoMapReduce.is_map_reduce());
        assert!(IndexType::JavaScriptMapReduce.is_static_map_reduce());
        assert!(!IndexType::AutoMapReduce.is_static_map_reduce());
        assert!(IndexType::AutoMap.is_auto());
        assert!(!IndexType::Faulty.is_static());
        assert!(IndexType::JavaScriptMapReduce.is_javascript());
        assert!(!IndexType::Map.is_javascript());
    }
}
