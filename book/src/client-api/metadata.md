# Document metadata

Every document has a `@metadata` object next to its own properties. The server keeps what
it knows about the document there (`@id`, `@collection`, `@change-vector`,
`@last-modified`, `@flags`, the names of its attachments, counters and time series), and
you can add keys of your own: they are stored with the document and come back with it.

In a session, `advanced().metadata_for(&doc)` gives you the metadata of a tracked entity as
a `MetadataDictionary`. The samples on this page use this entity:

```rust
{{#include ../../examples/src/metadata.rs:model}}
```

## Reading

```rust
{{#include ../../examples/src/metadata.rs:read}}
```

The typed getters take a key and return an `Option`:

| Getter | Returns |
|---|---|
| `get_string(key)` | `Option<&str>` |
| `get_bool(key)` | `Option<bool>` |
| `get_i64(key)` | `Option<i64>` |
| `get_f64(key)` | `Option<f64>` (integers convert) |
| `get_object(key)` | a nested object, `Option<&Map<String, Value>>` |
| `get_objects(key)` | an array of objects, `Option<Vec<&Map<String, Value>>>` |
| `get_array(key)` | an array of any values, `Option<&Vec<Value>>` |

A getter returns `None` when the key is missing and when its value has another JSON type;
nothing is converted between strings, numbers and booleans. The dictionary also
dereferences to the `serde_json::Map<String, Value>` it wraps, so `get`, `contains_key`,
`keys`, `iter`, `len` and the map's other methods are there too.

## Changing

```rust
{{#include ../../examples/src/metadata.rs:write}}
```

`insert` sets a key, `remove` removes one, and `clear` removes everything except what the
document needs to stay what it is (`@collection`, `@id`, `@change-vector`,
`@last-modified` and the type name). The next `save_changes` writes the document with its
new metadata, whether or not the entity changed.

Keys that start with `@` belong to the server: it maintains most of them itself and reads a
few as instructions (`@expires`, `@refresh`).

The dictionary borrows the session, so you can't keep it while you call `save_changes`. Ask
for it again afterwards: it then has what the save wrote, such as the new
`@change-vector`.

## Nested values

A value in the metadata can be an object or an array of objects, to any depth. A nested
object is a `Map<String, Value>` with the same typed getters. To change one, get it from the
dictionary with `get_object_mut` or `get_objects_mut`; a nested object has those methods
too, for the levels below it:

```rust
{{#include ../../examples/src/metadata.rs:nested}}
```

A change in a nested object is a change of the document's metadata like any other, and
`save_changes` writes it.

## What gets saved

The session compares the metadata with the document as it was loaded or last saved, the same
way it compares the entity. So setting a key to the value it already has, or changing a
value and changing it back, sends nothing. `has_changes`, `has_changed` and `what_changed`
see metadata changes as changes of the property `@metadata`:

```rust
{{#include ../../examples/src/metadata.rs:changes}}
```

For the article reviewed above, this returns `@metadata.Review.By (RemovedField)` and
`@metadata.Stage (NewField)`.

`is_changed()` on the dictionary says whether the metadata was changed through a
dictionary since the last save. `insert`, `remove` and `clear` only count when they change
something; every other mutable access (`get_object_mut`, `get_objects_mut`, the map's
`get_mut` or `entry`) counts without looking. It is a quick check that never misses a
change; `has_changed(&doc)` is the exact one. The same flag tells the default
[change tracking](session.md#change-tracking) to compare the document at the next save.

## Metadata outside the session

Elsewhere the metadata is a plain `serde_json::Map<String, Value>`: the metadata of each
revision from `revisions().get_metadata_for(id)`, `metadata()` of a subscription item,
`metadata` of a stream result, `metadata()` in the session events, and the metadata you
pass to bulk insert or keep with a compare-exchange value. The typed getters are there as
well, through the `MetadataExt` trait from the prelude:

```rust
{{#include ../../examples/src/metadata.rs:plain_maps}}
```

`metadata_for` fails for an entity the session doesn't track: an evicted one, one loaded
by another session or by a session with tracking off, and a projection. Revisions are
tracked, so you can read their metadata with `metadata_for`, but the session never saves
them, so changes to it are dropped.

## Coming from C#

| C# | Rust |
|---|---|
| `IMetadataDictionary` | `serde_json::Map<String, Value>` with `MetadataExt`; `MetadataDictionary` from `metadata_for` |
| `session.Advanced.GetMetadataFor(entity)` | `session.advanced().metadata_for(&doc)?` |
| `metadata["Key"]` (throws if missing) | `metadata.get("Key")`, or a typed getter; `metadata["Key"]` panics if missing |
| `metadata["Key"] = value` | `metadata.insert("Key".to_owned(), value.into())` |
| `GetString`, `GetLong`, `GetBoolean`, `GetDouble` | `get_string`, `get_i64`, `get_bool`, `get_f64`; `None` instead of an exception, and no conversion between types |
| `GetObject(key)` | `get_object(key)`, and `get_object_mut(key)` to change it |
| `GetObjects(key)` | `get_objects(key)`, and `get_objects_mut(key)` to change them |
| `ContainsKey`, `Keys`, `Count`, `Remove`, `Clear` | `contains_key`, `keys`, `len`, `remove`, `clear` |
| `new MetadataAsDictionary()` | `serde_json::Map::new()` |

Two things behave differently on purpose. A dictionary you got before `SaveChanges` is
disconnected from the session by the save in C#; in Rust the compiler makes you ask for it
again. And changing an object inside an array (`GetObjects(key)[0]["x"] = …`) replaces the
whole array with that object in C#; in Rust the object changes in place.
