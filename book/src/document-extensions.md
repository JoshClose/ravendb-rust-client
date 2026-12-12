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

> **Phase 4 status.** Each extension's operations work, sent through `store.operations()`
> or `store.maintenance()` without a session. Working with extensions through the session
> (`session.counters_for(id)`, `session.time_series_for(id, name)`, attachments and
> revisions in `session.advanced()`) arrives with the session.
