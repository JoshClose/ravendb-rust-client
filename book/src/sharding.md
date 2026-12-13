# Sharding

A sharded database splits its documents across several *shards*. Each shard is a database
group of its own, on one or more nodes. Clients talk to *orchestrators*, nodes that route
each request to the shards that hold the data. To a client, a sharded database looks like
any other: the store, its request executors and the operations work the same way.

## Create a sharded database

`DatabaseRecordBuilder::sharded` builds the record. Add at least one shard, each with its
nodes. Name the orchestrators too, or let the server pick them.

```rust
{{#include ../examples/src/sharding.rs:create}}
```

- `add_shard(n, |t| …)` configures a shard's topology like `with_topology` does for a
  regular database. `add_shard_topology(n, topology)` takes a `DatabaseTopology` you built
  yourself.
- `orchestrator(|o| …)` or `orchestrator_topology(topology)` sets the orchestrators.
- Building fails without a shard, or if a shard number is used twice.

The record's `sharding` field (`ShardingConfiguration`) holds the shards, orchestrators,
bucket ranges, prefixed settings and resharding state. `DatabaseRecord::is_sharded()` tells
the two kinds apart, and `topologies()` lists each shard's database group by its name
(`Orders$0`, `Orders$1`, …).

## Where documents go

The server hashes each document id into one of 1,048,576 buckets (`NUMBER_OF_BUCKETS`) and
keeps ranges of buckets on each shard. The client computes the same thing from the record:

```rust
{{#include ../examples/src/sharding.rs:shard_for}}
```

`ShardingConfiguration::bucket_for(id)` returns the bucket alone. Ids are compared without
case, and an id with a `$` (such as `orders/1$users/7`) is placed by the part after the
last `$`, so related documents can share a shard.

## Operations on one shard

`store.maintenance().for_shard(n)` returns an executor whose operations go to shard `n`
only, such as statistics of that shard:

```rust
{{#include ../examples/src/sharding.rs:for_shard}}
```

A request executor for a single shard is also available by name:
`store.request_executor(Some("Orders$1"))`.

## Sessions and queries

Sessions and queries work on a sharded database as on any other: the orchestrator sends
each request to the shards it concerns and merges the results. `shard_context` limits a
query to the shards that store some documents (`by_document_id`, `by_document_ids`) or the
shards of prefixed settings (`by_prefix`, `by_prefixes`):

```rust
{{#include ../examples/src/sharding.rs:session}}
```

[Data subscriptions](subscriptions.md) work on a sharded database too: a worker connects to
an orchestrator, which reads the subscription's documents from the shards.

## Prefixed sharding

A prefixed setting keeps all documents whose ids start with a prefix on chosen shards, for
example to keep a region's data on the nodes in that region. The prefix must end with `/`
or `-`.

```rust
{{#include ../examples/src/sharding.rs:prefixed}}
```

The server refuses to add or delete a prefix while documents with ids starting with it
exist, and to remove a shard from a prefix while that shard still holds the prefix's
buckets. Prefixed settings can also be given when the database is created, through
`ShardingConfiguration::prefixed`.

## Add shards and orchestrators

```rust
{{#include ../examples/src/sharding.rs:add_shard}}
```

- `AddDatabaseShardOperation` takes the nodes (`nodes`), or a replication factor
  (`replication_factor`) and lets the server pick them. `shard_number` picks the number;
  by default it is the next free one. A new shard holds no buckets until resharding moves
  some there.
- `AddNodeToOrchestratorTopologyOperation` and `RemoveNodeFromOrchestratorTopologyOperation`
  change which nodes orchestrate.
- `AddDatabaseNodeOperation::for_shard`, `PromoteDatabaseNodeOperation::for_shard` and
  `ModifyDatabaseTopologyOperation::for_shard` change one shard's database group, and
  `DeleteDatabasesOperation::for_shard` removes a shard from a node.

Licenses may limit sharding, for example to one node per shard; the server answers such
requests with `Error::LicenseLimit`.

## Coming from C#

| C# | Rust |
|---|---|
| `DatabaseRecordBuilder.Create().Sharded("db", b => b.AddShard(0, s => s.AddNode("A")))` | `DatabaseRecordBuilder::sharded("db", \|s\| s.add_shard(0, \|t\| t.add_node("A")))?` |
| `store.Maintenance.ForShard(1)` | `store.maintenance().for_shard(1)?` |
| `new AddPrefixedShardingSettingOperation(new PrefixedShardingSetting { Prefix = "eu/", Shards = [0] })` | `AddPrefixedShardingSettingOperation::new(PrefixedShardingSetting::new("eu/", [0]))` |
| `new AddDatabaseShardOperation("db", new[] { "A" })` | `AddDatabaseShardOperation::new("db")?.nodes(["A"])` |
| `ShardHelper.GetShardNumberFor(record.Sharding, id)` | `record.sharding?.shard_number_for(id)` |

| `session.Query<Order>().Customize(x => x.ShardContext(s => s.ByDocumentId("companies/1")))` | `session.query::<Order>().shard_context(\|s\| { s.by_document_id("companies/1"); })` |

The C# client has no public operation for moving buckets between shards (resharding); the
Studio and the server's admin endpoints do that.
