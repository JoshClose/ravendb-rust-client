# Architecture decision records

Design decisions for `ravendb-client` that are hard to change later. PLAN.md §4.5 lists the
decisions to make early; §11 records the project-level decisions already taken.

| ADR | Title | Status |
|---|---|---|
| [0001](0001-session-model.md) | Session model and unit of work | Accepted |
| [0002](0002-query-api.md) | Query API | Accepted |
| [0003](0003-indexes.md) | Index definitions | Accepted |
| [0004](0004-conventions-and-interop.md) | Conventions and .NET interop | Accepted |
| [0005](0005-blocking-api.md) | Blocking API | Accepted |
| [0006](0006-date-library.md) | Date and time library | Accepted |
| [0007](0007-transport-and-commands.md) | Transport, commands and operations | Accepted |
| [0008](0008-changes-transport.md) | Changes API transport | Accepted |
| [0009](0009-aggressive-caching-scope.md) | Aggressive caching scope | Accepted |
| [0010](0010-typed-time-series-values.md) | Typed time-series values | Accepted |
| [0011](0011-subscriptions.md) | Subscriptions | Accepted |
| [0012](0012-embedded-server.md) | Embedded server: download, cache and run | Accepted |
| [0013](0013-blocking-facade.md) | The blocking facade | Accepted |

## Process

1. Copy [template.md](template.md) to `NNNN-short-title.md` with the next free number.
2. Open it with status "Proposed" in a pull request, and add it to the table above.
3. When it is decided, set the status to "Accepted" (or "Rejected") and the date. Later
   changes get a new ADR that supersedes the old one; accepted ADRs are not rewritten.

ADRs are written on `v6.2` and merged forward, like other shared files. An ADR that only
concerns 7.2 features says so in its context.
