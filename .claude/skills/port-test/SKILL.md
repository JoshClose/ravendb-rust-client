---
name: port-test
description: Turn a RavenDB client test (from the MIT Node.js, Python or Java clients, or a C# test used only as a behavior reference) into a Rust integration or unit test for ravendb-client. Use when porting tests for a feature or a RavenDB_XXXXX issue, or when a sync report lists new upstream tests.
---

# Port a test

## 1. Pick the source

| Source | License | How to use it |
|---|---|---|
| Node.js client tests (`test/Ported/…`, `test/Issues/RavenDB_XXXXX.ts`) | MIT | Port it |
| Python client tests | MIT | Port it |
| Java client tests | MIT | Port it |
| C# tests (`test/FastTests`, `test/SlowTests`, `test/SlowTests.Issues`) | AGPL | **Reference only.** Read it to learn the behavior, then write your own test. Never copy code, names of helpers or comments. |

Prefer a reference-client port of the same C# test when one exists. For 6.2-only behavior
there is no reference client: write the test from the C# behavior.

## 2. Decide the kind of test

- **Unit test** (no server) when the test only checks what the client produces or parses:
  generated RQL and parameters, request URL and body, conventions (inflector, ids), serde
  round trips. Put it in `#[cfg(test)] mod tests` next to the code.
- **Integration test** when it needs a server. Put it under `crates/ravendb-client/tests/`,
  grouped by area (sessions, queries, indexes, …), with issue tests under an `issues` module:
  Node's `RavenDB_14989.ts` becomes `issues/ravendb_14989.rs`.

## 3. Write it

Header comment with the source:

```rust
// Ported from ravendb-nodejs-client test/Issues/RavenDB_14989.ts (MIT).
```

Every server test is marked `#[ignore = "requires a RavenDB server"]`, gets a fresh database
from `ravendb_test_driver::database()`, and returns `Result` so `?` works. The client side
of this sketch (`DocumentStore`) doesn't exist yet; follow the current API.

```rust
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_and_load() -> Result<(), Box<dyn std::error::Error>> {
    // A database with a unique name on the shared test server; deleted when dropped.
    let db = ravendb_test_driver::database().await?;
    let store = DocumentStore::new([db.server_url()], db.name()).initialize().await?;
    // ...
    Ok(())
}
```

Translation rules:

| Source idiom | Rust |
|---|---|
| `using (var session = store.OpenSession())` / `store.openSession()` | `let session = store.open_session();` (one session per block, like the source) |
| `Assert.Equal(expected, actual)` / `assert.strictEqual(actual, expected)` | `assert_eq!(actual, expected)` |
| `Assert.Throws<ConcurrencyException>(…)` / `await throwsAsync(…)` | `assert!(matches!(result, Err(Error::Concurrency { .. })))` |
| `WaitForIndexing(store)` / `testContext.waitForIndexing(store)` | The test driver's wait-for-indexing helper |
| Test entity classes (`User`, `Company`) | Structs with `serde` and `#[derive(Document)]`, field names as the source serializes them |
| LINQ query (`session.Query<User>().Where(x => x.Name == "a")`) | `session.query::<User>().where_equals("Name", "a")` or raw RQL (ADR-0002) |
| JS or Python `null` checks | `Option` |
| `[Theory]` with data rows, `describe.each` | One test per case, or a loop with the case in the assertion message |
| `Skip` / license-only tests | `#[ignore = "reason"]`; licensed features get their own gate (see nightly.yml) |

Keep the test's intent and assertions; don't add assertions the source doesn't make unless
they check the Rust-specific API.

## 4. Run it

```sh
cargo test -p ravendb-client <test_name> -- --include-ignored
```

The server is this branch's pinned version. A test that passes on 7.2 but is about a 7.2-only
feature belongs on `v7.2`; shared tests go on `v6.2` with the code they cover.

## 5. Bookkeeping

- If the code under test is now fully covered, its port-map entries can move to `ported`
  (porting guide §7). Never mark a file as synced without tests.
- If a sync report listed the C# test, note in the report which Rust test covers it.
