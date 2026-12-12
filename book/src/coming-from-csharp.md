# Coming from C#

*Coming in stages, complete in Phase 8:* how C# client concepts map to this crate (LINQ versus the query builder, sync versus async, overloads versus builders, exceptions versus `Error`).

## Sessions

The session works like C#'s `IAsyncDocumentSession`: a unit of work with an identity map,
change tracking and one batch per `SaveChanges`. The differences come from Rust's
ownership rules. See [Session](client-api/session.md) for the details.

| C# | Rust |
|---|---|
| `store.OpenAsyncSession()` / `OpenSession()` | `store.open_session()?` (one async API; the synchronous one is the [blocking API](client-api/blocking.md)) |
| `OpenAsyncSession(new SessionOptions { … })` | `store.open_session_with(SessionOptions::new()…)?` |
| `class User { public string Id { get; set; } }` | `#[derive(Serialize, Deserialize, Document)] struct User { id: Option<String>, … }` |
| `await session.LoadAsync<User>("users/1")` (entity or `null`) | `session.load::<User>("users/1").await?` (`Option<Doc<User>>`) |
| `session.Include(x => x.CompanyId).LoadAsync<User>(id)` | `session.load::<User>(id).include("CompanyId").await?` |
| `await session.LoadAsync<User>(ids)` | `session.load_many::<User, _, _>(ids).await?` |
| `await session.StoreAsync(user)` | `let user = session.store(user).await?;` (returns the handle) |
| `await session.StoreAsync(user, id)` | `session.store_with_id(user, id)?` |
| `await session.StoreAsync(user, changeVector, id)` | `session.store_with_change_vector(user, id, Some(cv))?` |
| `user.Name = "x";` | `user.modify(\|u\| u.name = "x".into());` |
| `session.Delete(user)` / `Delete(id)` | `session.delete(&user)?` / `delete_by_id(id)?` |
| `await session.SaveChangesAsync()` | `session.save_changes().await?` |
| `session.Advanced.X` | `session.advanced().x()` |
| `Advanced.GetMetadataFor(user)["Key"]` | `session.advanced().metadata_for(&user)?.get_string("Key")` |
| `Advanced.WhatChanged()` | `session.advanced().what_changed()?` |
| `Advanced.LoadStartingWithAsync<User>("users/")` | `session.advanced().load_starting_with::<User>("users/").await?` |
| `store.OnBeforeStore += (s, e) => …` | `store.on_before_store(\|e\| …)` (keep the `EventRegistration` to unregister) |
| `e.Entity as User` in an event | `e.entity::<User>()` / `e.entity_mut::<User>()` |
| `ConcurrencyException` | `Error::Concurrency { .. }` |
| `NonUniqueObjectException` | `Error::NonUniqueObject { .. }` |

Things that are new in Rust:

- **Handles.** The session owns its entities; you get `Doc<T>` handles to them. Change an
  entity with `modify` or a `write()` guard, and never hold a guard across `.await`
  (`save_changes` reports `Error::EntityLocked`, and clippy warns).
- **One type per document in a session.** Loading an id as another type than the one the
  session tracks fails with `Error::TypeMismatch`. Model polymorphic documents as an enum.
- **Dirty flags.** By default only entities you borrowed mutably are compared with their
  documents at save time. `ChangeTracking::FullDiff` compares every entity, as C# does.
- **`Raven-Rust-Type`.** The type name in the metadata is the Rust one, unless you register
  the .NET type name in the conventions.

## Queries

Rust has no LINQ, so every C# query becomes a `DocumentQuery` chain. That is the
builder behind C#'s `session.Advanced.AsyncDocumentQuery<T>()`. It writes the same RQL
for the same calls. See [Querying](querying/querying.md) for the details.

| C# (LINQ or `DocumentQuery`) | Rust |
|---|---|
| `session.Query<User>()` / `Advanced.AsyncDocumentQuery<User>()` | `session.query::<User>()` |
| `session.Query<User, Users_ByName>()` | `session.query_index_type::<UsersByName, User>()` |
| `session.Query<User>("Users/ByName")` | `session.query_index::<User>("Users/ByName")` |
| `session.Query<User>(collectionName: "People")` | `session.query_collection::<User>("People")` |
| `Advanced.AsyncRawQuery<User>(rql)` | `session.raw_query::<User>(rql)` |
| `.Where(x => x.Name == "John")` | `.where_equals("Name", "John")` |
| `.Where(x => x.Age > 30 && x.Age <= 40)` | `.where_greater_than("Age", 30).and_also().where_less_than_or_equal("Age", 40)` |
| `.Where(x => x.Name == "A" \|\| x.Name == "B")` | `.where_equals("Name", "A").or_else().where_equals("Name", "B")` |
| `.Where(x => !(…))` | `.not().open_subclause()…close_subclause()` |
| `.Where(x => x.Name.In(names))` | `.where_in("Name", names)` |
| `.Where(x => x.Tags.ContainsAny(tags))` | `.contains_any("Tags", tags)` |
| `.Where(x => x.Name.StartsWith("Jo"))` | `.where_starts_with("Name", "Jo")` |
| `.Where(x => x.Name == CmpXchg.Value<string>("key"))` | `.where_equals_method("Name", CmpXchg::value("key"))` |
| `.Search(x => x.Bio, "rust")` | `.search("Bio", "rust")` |
| `.OrderBy(x => x.Name)` / `.OrderByDescending(x => x.Age)` | `.order_by("Name")` / `.order_by_descending_with("Age", OrderingType::Long)` |
| `.Skip(10).Take(5)` | `.skip(10).take(5)` |
| `.Distinct()` | `.distinct()` |
| `.Include(x => x.CompanyId)` | `.include("CompanyId")` |
| `.Statistics(out var stats)` | `.statistics(&mut stats)` (read `stats` after the query runs) |
| `.Customize(x => x.WaitForNonStaleResults())` | `.wait_for_non_stale_results(None)` |
| `.Select(x => new NameOnly { x.Name })` / `ProjectInto<NameOnly>()` | `.project_into::<NameOnly>()` |
| `.SelectFields<NameOnly>("Name")` | `.select_fields::<NameOnly>(["Name"])` |
| `.Select(x => new { Full = x.First + " " + x.Last })` | `.select_fields_with::<P>(QueryData::custom_function("x", "{ Full: x.First + ' ' + x.Last }"))` |
| `.GroupBy(x => x.Title).Select(g => new { Title = g.Key, Count = g.Count() })` | `.group_by(["Title"]).select_key("Title").select_count().as_projection::<P>()` |
| `.Filter(x => x.Age > 30)` | `.filter(\|f\| { f.greater_than("Age", 30); })` |
| `.AggregateBy(x => x.ByField(u => u.Region))` | `.aggregate_by(\|f\| f.by_field("Region"))` |
| `.Spatial(x => x.Location, c => c.WithinRadius(10, lat, lng))` | `.spatial("Location", \|c\| c.within_radius(10.0, lat, lng))` |
| `await q.ToListAsync()` | `q.await?` or `q.to_list().await?` |
| `await q.FirstOrDefaultAsync()` / `SingleAsync()` | `q.first_or_none().await?` / `q.single().await?` |
| `await q.CountAsync()` / `AnyAsync()` | `q.count().await?` / `q.any().await?` |
| `q.ToString()` | `q.to_string()` (the RQL; unlike C#, it leaves the query unchanged) |

Field names are strings: the names in the JSON documents, such as `"Address.City"`.
LINQ's method translation (`string.IsNullOrEmpty`, arithmetic in `Where`, `let`) has no
counterpart. Write that logic as RQL in a `raw_query`, a filter or a JavaScript projection.

