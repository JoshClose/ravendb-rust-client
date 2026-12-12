# Coming from C#

*Coming in stages, complete in Phase 8:* how C# client concepts map to this crate (LINQ versus the query builder, sync versus async, overloads versus builders, exceptions versus `Error`).

## Sessions

The session works like C#'s `IAsyncDocumentSession`: a unit of work with an identity map,
change tracking and one batch per `SaveChanges`. The differences come from Rust's
ownership rules. See [Session](client-api/session.md) for the details.

| C# | Rust |
|---|---|
| `store.OpenAsyncSession()` / `OpenSession()` | `store.open_session()?` (one async API) |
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
