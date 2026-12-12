# Document extensions

Extensions are data kept with a document but stored and changed apart from its JSON:

| Extension | What it holds | Page |
|---|---|---|
| Attachments | named binary content (files, images) | [Attachments](document-extensions/attachments.md) |
| Counters | named 64-bit integers that many clients can increment at once | [Counters](document-extensions/counters.md) |
| Time series | timestamped numeric values, with rollups and retention policies | [Time series](document-extensions/time-series.md) |
| Revisions | copies of the document as it was after each change | [Revisions](document-extensions/revisions.md) |

The document's metadata lists its attachments (`@attachments`), counters (`@counters`)
and time series (`@timeseries`), and its `@flags` say which extensions it has.

Each extension can be used in two ways. Through the session, changes wait for
`save_changes` and go in the same batch as the documents: `session.advanced().attachments()`,
`session.counters_for(id)` and `session.advanced().revisions()`. Through operations, sent with
`store.operations()` or `store.maintenance()`, each call is its own request. Each page covers
both.

> **Phase 2 status.** Time series through the session (`session.time_series_for(id, name)`)
> come later in Phase 2. Until then, use the time-series operations.
