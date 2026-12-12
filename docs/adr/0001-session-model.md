# ADR-0001: Session model and unit of work

- **Status:** Accepted
- **Date:** 2026-12-11 (proposed and accepted)
- **Related:** PLAN.md §4.3, §4.4, §4.5 item 1, Phase 2; spike in `spikes/session-model/`;
  ADR-0004 (identity derive, conventions), ADR-0005 (blocking facade)

## Context

The session is the API users touch most, and the part of the C# client that leans hardest on
the garbage collector. From `src/Raven.Client/Documents/Session/` at 7.2.11:

- **Identity map.** `InMemoryDocumentSessionOperations` keeps `DocumentsById` (case-insensitive,
  `DocumentsById.cs`) and `DocumentsByEntity` (keyed by object reference). Both point to a
  `DocumentInfo` (`DocumentInfo.cs`): id, change vector, concurrency mode, `IgnoreChanges`,
  metadata, the **JSON snapshot** (`Document`), the entity, and `IsNewDocument`.
- **One instance per id.** `TrackEntity` returns the instance already tracked and ignores the
  server's copy ("we adhere to the current Unit of Work instance"). Loads
  (`Operations/LoadOperation.cs`), query results (`Operations/QueryOperation.cs`) and includes
  all go through it. Includes are kept as raw JSON (`IncludedDocumentsById`) until loaded
  with a type. Storing a *different* object under a tracked id throws
  `NonUniqueObjectException`.
- **Snapshot-based change detection.** `SaveChanges` → `PrepareForEntitiesPuts` serializes
  **every** tracked entity and compares it with its snapshot (`Json/BlittableOperation.cs`
  `EntityChanged`, skipping `@id`, `@change-vector`, `@last-modified`). `HasChanges`,
  `WhatChanged` and `HasChanged` do the same. Deletes, then puts, then deferred commands go
  into one batch.
- **Events mutate the real entity.** `OnBeforeStore` runs for changed entities only. It gets
  the entity object and may change it and its metadata; the entity is then re-serialized.
- **The session writes back into the entity.** After the batch (`Operations/BatchOperation.cs`)
  the snapshot becomes the document that was sent, the metadata and change vector come from
  the results, generated ids are set on the entity (`TrySetIdentity`), and PATCH results
  repopulate the entity (`PopulateEntity`). `Refresh` copies fresh values into the same
  instance, property by property.
- **Advanced:** `Evict`, `Clear`, `IgnoreChangesFor`, `Defer`, `GetMetadataFor`,
  `GetChangeVectorFor`, no-tracking sessions, optimistic concurrency, and preservation of
  JSON properties the model doesn't have (`PreserveDocumentPropertiesNotFoundOnModel`,
  default true).

All of it assumes that the user and the session share one mutable object. The Node.js,
Java and Python clients copy that design unchanged, because they also have a GC. None of them
shows how to do this in Rust. In Rust the session can't hand out a `&mut T` and still be
callable (`&mut self`) while the user holds it. The entity must either be shared (`Arc` plus
interior mutability) or not shared at all. The futures must be `Send`, so that sessions work
in spawned tokio tasks, and no lock guard may be held across `.await`.

Whatever we choose here shapes every later session feature: includes, lazy operations, events,
cluster-wide transactions, attachments, counters and time series, and the blocking facade.

## Options

### Option A: tracked handles, `Doc<T>` (prototyped)

`load::<T>` returns `Doc<T>`, a cloneable `Send + Sync` handle (`Arc` around an `RwLock<T>`
plus a dirty flag) to the entity in the session's identity map. Loading the same id again
returns the same handle. You change the entity with `modify(|t| …)` or through a `write()`
guard. `save_changes` serializes the tracked entities, compares them with the JSON snapshots
and sends one batch. The identity map is type-erased (`Arc<dyn Tracked>`), and `load::<T>`
downcasts.

```rust
let alice: Doc<User> = session.load::<User>("users/1").await?.expect("exists");
alice.modify(|u| u.name = "Alicia".into());       // or: alice.write().name = …;
let again = session.load::<User>("users/1").await?.unwrap(); // no request
assert!(again.ptr_eq(&alice));                    // one entity per id

let carol = session.store(User::new("Carol")).await?;         // Doc<User>, HiLo id
let acme = session.store_with_id(Company::new("Acme"), "companies/")?; // server-generated
session.save_changes().await?;                   // one batch: PUT users/1, users/1-A, companies/
println!("{}", acme.id().unwrap());              // the handle learned the generated id

let company_id = alice.read().company_id.clone(); // copy out before the next .await
```

Pros: every C# behavior above maps directly onto it. Cons: entities are only reachable through
a guard or a closure, and the lock brings rules of its own (see Evidence).

### Option B: owned values (prototyped)

`load::<T>` returns a plain `T`. The session keeps the snapshot and change vector, but not the
entity. To update, you call `store(&mut value)` again; it serializes the value right away into
a pending body, and `save_changes` compares pending bodies with snapshots. The identity map
holds only JSON. `OnBeforeStore` gets a `T` rebuilt from that JSON, through a function pointer
captured at `store::<T>` time.

```rust
let mut alice: User = session.load::<User>("users/1").await?.expect("exists");
alice.name = "Alicia".into();
session.store(&mut alice).await?;                // required, or the change is silently lost
let mut carol = User::new("Carol");
let carol_id = session.store(&mut carol).await?; // HiLo id returned and written back
session.save_changes().await?;
```

Pros: plain values everywhere, with no locks, guards or downcasts. Saves cost only as much as
what was stored. It feels like `sqlx` or the `mongodb` driver. Cons: it gives up identity, and
with identity most of the unit of work (see Evidence).

### Option C: entities borrowed from the session (rejected by the compiler)

`fn load(&mut self, id) -> &mut T` is the literal translation. You can't hold two loaded
entities at once, and you can't call the session while holding one. A `compile_fail` doctest
in `spikes/session-model/src/lib.rs` shows the E0499 error. It isn't viable.

### Option D: typed keys into a session-owned arena (not prototyped)

`load` returns `DocKey<T>`, and you access the entity through the session:
`session[&alice].name = …`. There are no locks, the borrow checker enforces exclusive access,
and `IndexMut` could set dirty flags. But every access needs the session at hand. You can't
pass entities to other code or tasks, query results become `Vec<DocKey<T>>`, and a stale key
after `evict` is a runtime error. It inherits A's type erasure and diverges further from the
C# API shape than A or B. We didn't prototype it, because A provides the same identity
semantics without tying every access to the session.

## Evidence from the prototype

`spikes/session-model/` is a standalone crate (`cargo test`, `cargo clippy --all-targets -- -D
warnings`, `cargo run --release --example diff_cost`). Its parts:

- `src/server.rs` is an in-memory fake server: JSON documents with change vectors, GET with
  includes, a collection query, transactional batches with optimistic concurrency (an empty
  change vector means "must not exist"), server-generated ids, HiLo ranges and a stand-in
  for PATCH. Every request awaits `yield_now()`, so the futures really suspend.
- `src/common.rs` holds what both designs share: a port of `EntityChanged`/`CompareBlittable`
  producing `DocumentsChanges`, unknown-field preservation, the concurrency-mode rules, HiLo,
  and `BeforeStoreEvent`.
- `src/tracked.rs` is design A and `src/owned.rs` is design B.
- **`tests/a_tracked.rs` and `tests/b_owned.rs` are the side-by-side comparison:** the same 21
  scenarios, with the same names and in the same order. Diff the two files.
- `tests/send_proofs.rs`, `tests/lint_proof.rs`, the doctests in `src/lib.rs` and
  `examples/diff_cost.rs` hold the proofs and the measurements.

### Scenarios

| Scenario | A: tracked handles | B: owned values |
|---|---|---|
| s01 new documents, generated ids | HiLo id written into the entity; the handle learns a server-generated id; later saves update that document | HiLo id returned. **A server-generated id never reaches the caller; storing again creates a duplicate document** |
| s02 load, modify, save | One PUT for the changed document; a clean save sends no request | Same, but only after `store()` |
| s03 same id loaded twice | Same handle, no request; both edits land | No request but deserialized again; two independent copies. **Last `store()` wins, the first edit is silently lost** |
| s04 delete (by entity, by id) | Works; then known missing, no request | Works (by id) |
| s05 `what_changed`, `has_changes` | Sees a mutation immediately, field by field | **Sees nothing until `store()`** |
| s06 evict | Changes dropped; the handle keeps working, detached; reload gives a new handle | Works (by id) |
| s07 refresh | Overwrites in place; **every clone of the handle sees it** | Returns a new value; other copies stay stale |
| s08 `ignore_changes_for` | Works | Works (by id) |
| s09 `OnBeforeStore` mutates the entity | The caller's entity has the change; the next diff is clean | The event runs on a copy. **The caller's value never sees it; the next `store()` shows a spurious revert** |
| s10 query results merge into the identity map | The query returns the tracked handle; the local version wins over the server's | A pending store wins; edits not yet stored aren't in the third copy the query returns |
| s11 includes | Served from the includes, no request | Same; a `Company` value doesn't know its own id |
| s12 no-tracking | Different handles, a request each; `try_into_inner()` gives a plain `T` | Plain values |
| s13 optimistic concurrency | `ConcurrencyException` equivalent; a failed save keeps changes pending | Same |
| s14 new object with a loaded id | **`NonUniqueObject` error, as in C#** | **Silent overwrite that wipes fields the new object didn't set** |
| s15 PATCH result | The entity is repopulated; the patch survives the next save | The copy is stale. **Storing it reverts the patch** |
| s16 fields the model doesn't know | Preserved | Preserved |
| s17 `1` written by another client, `f64` in the model | No spurious change (numeric comparison) | Same |
| s18 same id loaded as another type | `TypeMismatch` error | **Deserializes, and storing it overwrites the user with a `Company`-shaped document** |
| s19 borrowing while calling the session | The session never blocks on an entity: `what_changed` returns `EntityLocked`. **User code deadlocks itself** with a write guard plus a second borrow of the same id on one thread (the test leaks a thread to show it) | Nothing to deadlock |
| s20 metadata | Works | Works |
| s21 model fields missing from the document | With dirty flags nothing is saved; with the full diff the document is rewritten with the defaults, as in C# | Rewritten only if stored |

### Async, `Send` and lock rules

- In both designs every session future is `Send`: load, load with includes, query, store,
  refresh and save. Both session types are `Send + Sync`, and so is `Doc<T>`. Proven at
  compile time in `tests/send_proofs.rs`, which runs 16 sessions in spawned tasks on a
  multi-threaded runtime and modifies a `Doc<T>` from another task.
- Async methods take `&mut self`, so the compiler rules out concurrent operations on one
  session. C# checks this at run time (`AsyncTaskHolder`).
- A `Doc<T>` guard held across `.await` doesn't compile inside a spawned task. The compiler
  reports "`RwLockWriteGuard<'_, User>` … is not `Send` … await occurs here" (`compile_fail`
  doctest). The same happens for a **temporary** guard in an awaited call's arguments
  (`session.load(alice.read().company_id…).await`), which is easy to write by accident; the
  fix is to copy the value out first.
- Clippy's `await_holding_lock` catches both cases even where `Send` isn't required.
  `tests/lint_proof.rs` uses `#[expect(clippy::await_holding_lock)]` on such code, so
  `clippy -D warnings` passes only if the lint fires. **Finding:** the first version wrapped the
  guards in our own `DocRef`/`DocMut` structs, and the lint missed them, because it only knows
  std and parking_lot guard types. Only `await_holding_invalid_type` plus a clippy.toml entry
  caught them, and downstream crates won't have our clippy.toml. Making `DocRef`/`DocMut`
  **type aliases of the std guards** gives every user the check, since the lint is on by
  default.
- The session itself only `try_`-locks entities. A guard the user still holds becomes
  `Error::EntityLocked` instead of a deadlock. The id write-back after a successful save is
  skipped in that case, since it must not fail after the server has committed.

### Type erasure and serde round trips

- Design A stores `Arc<dyn Tracked>` and downcasts through trait upcasting to
  `Arc<dyn Any + Send + Sync>` (stable since Rust 1.86; our MSRV is 1.92). The downcast costs
  nothing measurable. The price is a runtime `TypeMismatch` when one id is loaded as two
  types. C# can load a base type; Rust has no inheritance, so polymorphic documents need an
  enum type.
- Design B needs no `dyn Any`. Its one typed hook, the event, costs a JSON → `T` → JSON round
  trip per changed document.
- Both designs: includes stay raw JSON until loaded with a type, so the type is only fixed at
  first typed use, as in C#.
- Both designs: serde needs four corrections to behave like C#:
  1. Numbers compare numerically (serde_json says `1 != 1.0`).
  2. Unknown fields are found by re-serializing the entity at load and merged back on save.
  3. The identity field is removed from the body and filled in from `@metadata.@id` (a job for
     `#[derive(Document)]`).
  4. A model field missing from the document shows up as a `NewField`. That is C# behavior too,
     as far as `CompareBlittable` shows.

### Measured cost

Release build, Windows 11, Rust 1.99.1, a current-thread runtime, a test machine (not a
benchmark rig). Each run loads N users of about 300 bytes of JSON each, changes 1 % of them, and
reloads 10 % of the ids. The load and save columns include the fake server's own work.
Repeated runs varied by about ±15 %. Times are in milliseconds.

| Docs | Design | Load (query) | `has_changes`, clean | `what_changed`, 1 % changed | `save_changes`, 1 % changed | `save_changes`, clean | Reload 10 % of ids |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1,000 | A, full diff (C# behavior) | 3.9 | 1.6 | 1.6 | 2.1 | 1.6 | 0.02 |
| 1,000 | A, dirty flags | 3.6 | 0.00 | 0.03 | 0.09 | 0.02 | 0.01 |
| 1,000 | B | 3.4 | 0.00 | 0.02 | 0.15 | 0.05 | 0.21 |
| 5,000 | A, full diff (C# behavior) | 21.8 | 12.3 | 10.2 | 10.2 | 10.1 | 0.13 |
| 5,000 | A, dirty flags | 24.5 | 0.11 | 0.22 | 0.71 | 0.17 | 0.08 |
| 5,000 | B | 21.1 | 0.03 | 0.16 | 0.91 | 0.37 | 1.46 |
| 20,000 | A, full diff (C# behavior) | 108 | 80 | 81 | 64 | 61 | 0.78 |
| 20,000 | A, dirty flags | 108 | 0.53 | 1.24 | 3.22 | 0.86 | 0.52 |
| 20,000 | A, dirty flags, unknown fields not preserved | 87 | 0.52 | 1.24 | 3.31 | 0.87 | 0.51 |
| 20,000 | B | 118 | 0.13 | 0.95 | 5.17 | 2.08 | 8.37 |

What the numbers say:

- **The full diff costs about 3 to 4 µs per tracked document**, every time `save_changes`,
  `has_changes` or `what_changed` runs. That is the C# algorithm. It costs under 2 ms for a
  typical session of up to 1,000 documents, but 60 to 80 ms per call at 20,000.
- **With dirty flags, A costs about what B costs.** In A, `write`/`modify` set a per-entity
  `AtomicBool`, and only flagged entities are serialized and compared. Saving 200 changes out
  of 20,000 took 3.2 ms in A and 5.2 ms in B. What remains on a clean session is a scan of
  the flags plus a sort that keeps the batch order deterministic; it can be optimized.
- **Identity-map hits: A is about 16× cheaper.** A clones an `Arc` and downcasts (0.26 µs per
  load). B deserializes every time (4.2 µs).
- **Preserving unknown fields adds about 20 % to load** (one extra serialization per document:
  108 ms against 87 ms at 20,000).

### Where each design hurts

**A, tracked handles**
1. Every access goes through a guard or a closure: `alice.read().name`, `alice.modify(|u| …)`.
   A value that has to live past an `.await` must be cloned out first.
2. Self-deadlock: a write guard plus any second borrow of the same id on the same thread
   blocks forever, and the same id loaded twice is the same lock. The session's own methods
   avoid this with `try_` locks, but user code doesn't.
3. Type erasure turns "same id, different type" into a runtime error.
4. Dirty flags are a deviation from C#. Interior mutability inside `T` (a `Cell`, a shared
   `Arc<Mutex<…>>`) bypasses the flag, and untouched documents are no longer rewritten with
   the model's defaults (s21). Turning the flags off brings back the C# behavior at the C# cost.
5. Bounds: `T: Serialize + DeserializeOwned + Send + Sync + 'static`.

**B, owned values**
1. Forgetting `store()` loses the change without any error, and `has_changes` and
   `what_changed` can't see it.
2. With no identity, two loads give two copies and the last store wins. A new object with a
   loaded id silently overwrites the document. `NonUniqueObjectException` can't exist.
3. Anything the session learns after `store()` can't reach the caller's copies: PATCH results,
   event mutations, refreshes and server-generated ids. Storing a stale copy later reverts the
   server-side change.
4. Types without an id field need the id carried next to the value everywhere.
5. Reloading a tracked id deserializes it again: 16× the cost of A.

## Decision

**Option A, tracked handles.** It keeps the C# unit of work, its identity map and its change
detection. The concrete shape:

- `Doc<T>` is a cloneable `Arc` handle. `modify(|t| …)` and `with(|t| …)` are the primary API,
  since a synchronous closure can't span an `.await`. `read()`/`write()` return **std guard
  types through type aliases**, never wrapper structs.
- The session never blocks on an entity lock. It reports `Error::EntityLocked` instead.
- The cell is an `RwLock`. `read()`/`write()` stay next to the closures: the compiler and
  clippy's default `await_holding_lock` lint already catch a guard held across `.await`.
- Dirty flags are on by default. A convention restores the C# full diff.
- JSON properties the model doesn't have are preserved by default, as in C#; the derive can
  turn that off per type to save about 20 % of load time.
- Plain values stay available where identity isn't needed: no-tracking sessions,
  `Doc::get()` (for `T: Clone`) and `Doc::try_into_inner()`.

The three strongest reasons:

1. **Correctness.** Design B turns guarantees that C# users rely on into silent data loss: a
   forgotten `store()`, two copies of one document, a new object overwriting a loaded one,
   stale copies reverting patches, duplicate documents from server-generated ids. Each of these
   is a passing test in `tests/b_owned.rs`. Design A reproduces every C# behavior in the
   scenario list; with dirty flags the only difference is s21.
2. **Traceability.** The project ports C# file by file (PLAN §1, §5). With A, `TrackEntity`,
   `PrepareForEntitiesPuts`, `BatchOperation.SetResult`, `RefreshInternal` and `HandlePatch`
   keep their structure and their names, and the reference clients' session tests port with
   mechanical changes. B would need redesigned semantics and rewritten tests.
3. **A's Rust-specific risks are contained and cheap.** Holding a guard across `.await` is a
   compile error in spawned tasks and a default clippy warning everywhere else. With dirty
   flags A's save cost tracks the number of changed documents, as B's does (3.2 ms against
   5.2 ms for 200 changes among 20,000), and its identity-map hits are 16× cheaper.

## Consequences

- **Public API.** `DocumentSession::load::<T>(id) -> Result<Option<Doc<T>>>` (later with
  `IntoFuture` builders for includes, per PLAN §4.4), `store(T) -> Doc<T>` (async, because
  HiLo may have to fetch a range), `store_with_id`, `store_with_change_vector`, `delete(&Doc<T>)`, `delete_by_id`,
  `save_changes`, plus `advanced()` for the rest. Entities don't need an id field: the handle
  knows its id.
- **`WhatChanged` / `HasChanges` / `HasChanged`** work as in C# and return ported
  `DocumentsChanges`. With dirty flags they only look at entities borrowed mutably (or whose
  metadata was accessed) since the last save.
- **`Evict` / `Clear`** take the handle. The handle stays usable but detached, and the next
  load returns a new handle. The docs must say so, since in C# you just drop the reference.
- **`Refresh`** updates in place, so every clone sees it, as C#'s property copy does.
  `IgnoreChangesFor`, metadata and change-vector access take `&Doc<T>`.
- **Includes** keep raw JSON in `IncludedDocumentsById` and materialize on the first typed
  load. Counter, time-series, compare-exchange and revision includes are caches beside the
  identity map and don't depend on this decision.
- **Lazy operations** resolve into the identity map, so `Lazy<Doc<T>>` becomes a lookup after
  `execute_all_pending_lazy_operations().await`. A lazy load of an id that is already tracked
  returns the existing handle, as in C#.
- **Events** are closures, `Fn(&mut BeforeStoreEvent) + Send + Sync`, registered on the store
  or the session. They get `&mut T` through `entity_mut::<T>()` while the session briefly
  holds the entity's write lock, in synchronous code. A handler must not borrow a captured
  `Doc<T>` of the same entity, or it deadlocks; the docs must say so. Events that need async
  work can't run there; C#'s are synchronous too.
- **Cluster-wide transactions.** Compare-exchange values in the session
  (`ClusterTransactionSession.cs`) get handles with the same snapshot and diff machinery.
  Atomic guards use the change vectors that entries already keep. The rule that forbids
  optimistic concurrency there ports unchanged.
- **Blocking facade (ADR-0005).** `Doc<T>` doesn't depend on the runtime, so the blocking
  session returns the same handles and guards are harmless. Nothing extra is needed.
- **`#[derive(Document)]` (ADR-0004)** provides the collection, the identity field and its
  serialized name (stripped from the body), and `set_id`. Its docs should recommend
  `#[serde(default)]` on the id field.
- **Port map.** `InMemoryDocumentSessionOperations.cs`, `DocumentInfo.cs`,
  `DocumentsById.cs`, `DocumentsChanges.cs`, `Operations/BatchOperation.cs`,
  `Operations/LoadOperation.cs`, `Operations/QueryOperation.cs` and
  `Json/BlittableOperation.cs` port with status `ported`, and the async/sync pairs as `merged`.
  The Newtonsoft glue for missing properties is `n/a`; serde re-serialization replaces it.
  This holds for both the 6.2 and 7.2 lines: the session core is shared code.
- **Docs.** The guide's "Sessions" page explains handles, `modify` versus guards, "copy out
  before `.await`", the self-deadlock rule, and the dirty-flag convention. The "Coming from
  C#" page maps `entity.Name = …` to `doc.modify(|e| e.name = …)`.

## Validation

- The first Phase 2 pull request ports the spike's 21 scenarios to integration tests against
  a real server, on both lines, and keeps the `Send` proofs and the clippy `#[expect]` proof
  in CI.
- The reference clients' session test suites (PLAN §6) pass with the Phase 2 exit criteria.
- Phase 8 benchmarks re-measure `save_changes` with many tracked documents. If the full diff
  becomes the default, the 1,000-document case must stay under a few milliseconds.

## Questions settled at acceptance

- **The cell's lock: `RwLock`.** `Mutex` needs only `T: Send` but makes every borrow
  exclusive. An atomic `RefCell` panics on conflict, which is deterministic, but its guards are
  `Send`, so the compiler wouldn't catch them across `.await`. `RwLock` keeps shared reads and
  the compile-time and lint checks; its cost is the self-deadlock rule above.
- **`read()`/`write()` stay**, returning std guard types through aliases. A closures-only API
  would make a guard across `.await` impossible, but the compile error in spawned tasks and the
  default clippy lint already cover that, and guards read better for multi-field access.
- **Change tracking defaults to dirty flags**, with the C# full diff as a convention. The
  difference shows only for documents that lack fields the model has (s21), and the full diff
  costs 60 to 80 ms per save at 20,000 tracked documents.
- **Unknown-field preservation is on by default**, as in C#, with a per-type opt-out in the
  derive. Losing fields another app wrote is worse than 20 % slower loads.

## Open questions (settled during Phase 2)

- The name and shape of the convention that turns the full diff back on.
- **Polymorphic documents** (`Raven-Clr-Type`/`Raven-Rust-Type`): enum dispatch in the derive,
  or a separate API?
- **Interop helpers** such as `impl Serialize for Doc<T>`, for returning entities from web
  handlers.
- The unstable `#[must_not_suspend]` lint (RFC 3014) would let us mark guards directly. Revisit
  if it stabilizes.
