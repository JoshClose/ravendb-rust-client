//! Port of `Raven.Client/Util/ClientShardHelper.cs` (internal in C#): shard names
//! (`database$shard`) and the bucket of a document id.

use super::{ShardBucketRange, ShardingConfiguration};
use crate::exceptions::{Error, Result};
use crate::util::ResourceNameValidator;

/// Port of `NumberOfBuckets`: 2^20 buckets.
pub const NUMBER_OF_BUCKETS: i32 = 1024 * 1024;

/// Port of `ToShardName`: `database$shard`.
pub(crate) fn to_shard_name(database: &str, shard_number: i32) -> Result<String> {
    if is_shard_name(database) {
        return Err(Error::invalid_argument(format!(
            "Expected a non shard name but got {database}"
        )));
    }
    ResourceNameValidator::assert_valid_database_name(database)?;
    if shard_number < 0 {
        return Err(Error::invalid_argument("Shard number must be non-negative"));
    }
    Ok(format!("{database}${shard_number}"))
}

/// Port of `ToDatabaseName`: the database a shard belongs to (the name itself if it isn't a
/// shard name).
pub(crate) fn to_database_name(shard_name: &str) -> Result<&str> {
    let Some((database_name, _)) = shard_name.split_once('$') else {
        return Ok(shard_name);
    };
    ResourceNameValidator::assert_valid_database_name(database_name)?;
    Ok(database_name)
}

/// Port of `TryGetShardNumberAndDatabaseName`: `Some((database, shard))` for a shard name.
pub(crate) fn shard_number_and_database_name(name: &str) -> Result<Option<(&str, i32)>> {
    let Some((database_name, shard)) = name.split_once('$') else {
        return Ok(None);
    };
    let shard_number = shard.parse().map_err(|_| {
        Error::invalid_argument(format!(
            "Unable to parse sharded database name: {database_name}"
        ))
    })?;
    Ok(Some((database_name, shard_number)))
}

/// Port of `IsShardName`.
pub(crate) fn is_shard_name(name: &str) -> bool {
    name.contains('$')
}

/// Port of `GetBucketFor(ShardingConfiguration, string)`.
pub(crate) fn bucket_for(configuration: &ShardingConfiguration, id: &str) -> i32 {
    // C#: Encodings.Utf8.GetBytes(id.ToLowerInvariant()).
    let lower_id = id.to_lowercase();
    let lower_id = lower_id.as_bytes();
    let mut bucket = raw_bucket_for(lower_id);
    for setting in configuration.prefixed.iter().flatten() {
        if lower_id.starts_with(&setting.prefix_bytes_lower_case()) {
            bucket += setting.bucket_range_start();
            break;
        }
    }
    bucket
}

/// Port of the private `GetBucketFor(ReadOnlySpan<byte>)`: ids with a `$` (an explicit shard
/// key, `orders/1$users/1`) hash only the part after the last `$`.
fn raw_bucket_for(mut buffer: &[u8]) -> i32 {
    let len = buffer.len();
    for i in (1..len).rev() {
        if buffer[i] != b'$' {
            continue;
        }
        buffer = &buffer[i + 1..];
        break;
    }
    let hash = xxhash_rust::xxh64::xxh64(buffer, 0);
    // The remainder is below 2^20, so it fits.
    (hash % NUMBER_OF_BUCKETS as u64) as i32
}

/// Port of `FindBucketShard`; `None` when there are no ranges.
pub(crate) fn find_bucket_shard(ranges: &[ShardBucketRange], bucket: i32) -> Option<i32> {
    let last = ranges.last()?;
    let prefix_range = bucket >> 20;
    for pair in ranges.windows(2) {
        let bucket_range_start = pair[0].bucket_range_start;
        if (bucket_range_start >> 20) != prefix_range {
            continue;
        }
        if bucket < pair[1].bucket_range_start {
            return Some(pair[0].shard_number);
        }
    }
    Some(last.shard_number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server_wide::sharding::PrefixedShardingSetting;

    #[test]
    fn shard_names() {
        assert_eq!(to_shard_name("db", 1).unwrap(), "db$1");
        assert!(to_shard_name("db$1", 1).is_err());
        assert!(to_shard_name("db", -1).is_err());
        assert!(to_shard_name("bad/name", 0).is_err());
        assert_eq!(to_database_name("db$3").unwrap(), "db");
        assert_eq!(to_database_name("db").unwrap(), "db");
        assert_eq!(
            shard_number_and_database_name("db$3").unwrap(),
            Some(("db", 3))
        );
        assert_eq!(shard_number_and_database_name("db").unwrap(), None);
        assert!(shard_number_and_database_name("db$x").is_err());
        assert!(is_shard_name("a$0"));
    }

    #[test]
    fn buckets() {
        let configuration = ShardingConfiguration::new();
        let bucket = bucket_for(&configuration, "Users/1");
        assert_eq!(bucket, bucket_for(&configuration, "users/1"));
        assert!((0..NUMBER_OF_BUCKETS).contains(&bucket));
        // Only the part after the last `$` counts.
        assert_eq!(
            bucket_for(&configuration, "orders/1$users/1"),
            bucket_for(&configuration, "users/1")
        );
        // A leading `$` is part of the id.
        assert_ne!(
            bucket_for(&configuration, "$users/1"),
            bucket_for(&configuration, "users/1")
        );

        let mut prefixed = ShardingConfiguration::new();
        let mut setting = PrefixedShardingSetting::new("users/", [1]);
        setting.bucket_range_start = 1 << 20;
        prefixed.prefixed = Some(vec![setting]);
        assert_eq!(bucket_for(&prefixed, "users/1"), bucket + (1 << 20));
        assert_eq!(
            bucket_for(&prefixed, "orders/1"),
            bucket_for(&configuration, "orders/1")
        );
    }

    #[test]
    fn finds_the_shard_of_a_bucket() {
        let ranges = [
            ShardBucketRange::new(0, 0),
            ShardBucketRange::new(349_525, 1),
            ShardBucketRange::new(699_050, 2),
            ShardBucketRange::new(1 << 20, 1),
        ];
        assert_eq!(find_bucket_shard(&ranges, 0), Some(0));
        assert_eq!(find_bucket_shard(&ranges, 349_524), Some(0));
        assert_eq!(find_bucket_shard(&ranges, 349_525), Some(1));
        assert_eq!(find_bucket_shard(&ranges, 1_000_000), Some(2));
        assert_eq!(find_bucket_shard(&ranges, (1 << 20) + 5), Some(1));
        assert_eq!(find_bucket_shard(&[], 5), None);
    }
}
