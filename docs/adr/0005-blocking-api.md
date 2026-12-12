# ADR-0005: Blocking API

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md §1, §4.5 item 5, §4.6, §11 decision 7, Phase 8

## Context

The C# client has a synchronous and an asynchronous variant of almost every API
(`IDocumentSession` and `IAsyncDocumentSession`, `Load` and `LoadAsync`), which roughly
doubles `Documents/Session`. Rust users who don't run an async runtime still want a client;
`reqwest` meets that need with a `blocking` module that wraps its async client on an internal
runtime.

## Options

### Option 1: Async only until parity, then a `blocking` facade (chosen)

The client is async-first on tokio. After parity (Phase 8), a `blocking` cargo feature adds a
`ravendb_client::blocking` module that wraps the async API: same names, synchronous methods,
an internal current-thread runtime.

### Option 2: Port both variants as C# has them

Pros: one-to-one with C#. Cons: doubles the porting and testing work for every feature, with
no gain over a wrapper.

### Option 3: Build the blocking facade from the start

Pros: blocking users are served early. Cons: every API change during the build-out has to be
mirrored in the facade while the async API is still moving.

## Decision

Option 1, decided on 2026-12-11 (PLAN §11, decision 7): async only until parity; the
`blocking` facade comes in Phase 8.

## Consequences

- Sync-only C# files are `merged` into the async port in the port map, not `todo`.
- Async APIs must stay wrappable: no API that only makes sense inside a runtime without a
  blocking equivalent (streams get an iterator form in the facade).
- Like `reqwest::blocking`, the facade panics if called from inside an async runtime; the
  docs say so.

## Validation

Phase 8: the facade exists, has guide pages with tested samples, and runs a subset of the
integration suite through the blocking API.

## Open questions

- How subscriptions and the Changes API look in the facade: iterators, callbacks on a
  background thread, or both.
  Resolved in [ADR-0013](0013-blocking-facade.md): the Changes API offers both; a
  subscription worker runs a synchronous processor on a thread of its own.
