# Attachments

An attachment is a named piece of binary content kept with a document: a profile picture,
a scanned contract, a PDF export. Attachments belong to their document. Deleting the
document deletes them, revisions of the document keep the attachments it had at the time,
and the document's metadata lists them under `@attachments` (with `HasAttachments` in its
`@flags`). The server stores content by its hash, so identical content attached to many
documents is stored once.

You can work with attachments in two ways:

- **Through the session** (`session.advanced().attachments()`): stores, deletes, renames,
  moves and copies wait for `save_changes` and go in its batch, with the session's other
  changes. Reads go to the server at once. See [In the session](#in-the-session).
- **With operations** that work on one attachment (or a list of them) without a session.
  They live in `ravendb_client::documents::operations::attachments` and run through
  `store.operations()`.

| Operation | What it does | Result |
|---|---|---|
| `PutAttachmentOperation` | stores an attachment, replacing one of the same name | `AttachmentDetails` |
| `GetAttachmentOperation` | reads one attachment, streamed | `Option<AttachmentResult>` |
| `GetAttachmentsOperation` | reads several attachments in one request | `AttachmentsEnumerator` |
| `DeleteAttachmentOperation` | deletes an attachment | `()` |
| `DeleteAttachmentsOperation` | deletes attachments of several documents in one request | `()` |
| `HeadAttachmentCommand` (a raw command) | checks that an attachment exists | `Option<String>` (its change vector) |

## Storing an attachment

Give the document ID, the attachment's name and the content. The content type is optional;
the server keeps whatever you send and returns it when the attachment is read.

```rust
{{#include ../../examples/src/attachments.rs:put}}
```

The document must exist. Names are unique within a document and compared without regard to
case, so storing `Photo.png` replaces `photo.png`.

`AttachmentDetails` describes the stored attachment: its name, document ID, content type,
size, a Base64 hash of the content, and its change vector.

### Content from a stream

Content can be bytes (`Vec<u8>`, `bytes::Bytes`, a static slice or a `String`) or a
`StreamBody`, which is read while the request is sent:

```rust
{{#include ../../examples/src/attachments.rs:put_stream}}
```

`StreamBody::new` takes a `Stream` of `std::io::Result<Bytes>` chunks instead of a reader.

A stream can be sent only once. That matters in a cluster: when a node fails during the put,
the request executor normally retries on the next node, and it can do that with bytes but
not with a stream that is already half sent. A put from a stream fails with
`Error::InvalidOperation` instead of being retried, as does a second put with the same
`StreamBody`. Use bytes when the put must survive a failover. (The C# client asks for a
seekable stream and rewinds it for each attempt.)

The session takes the same content, and streams it with its batch. See
[Storing from a stream](#storing-from-a-stream).

## Reading an attachment

`GetAttachmentOperation` returns `None` when the document or the attachment doesn't exist.
Otherwise you get an `AttachmentResult`: the attachment's `details`, and its content as an
`AttachmentStream`.

```rust
{{#include ../../examples/src/attachments.rs:get}}
```

The content is not read with the response: `AttachmentStream` reads it from the connection
as you consume it. Use it as a `futures::Stream` of byte chunks, as a
`tokio::io::AsyncRead` (to copy it into a file with `tokio::io::copy`, for example), or call
`bytes()` to read the rest into memory.

> **Read it or drop it.** Until the stream is read to the end or dropped, it holds an HTTP
> connection of the store. Don't keep unread results around.

The request timeout covers the server's answer, not the time spent reading the content.
To bound that, wrap your read in `tokio::time::timeout`.

### Part of an attachment

`range(from, to)` reads only the bytes from `from` to `to`, both included, with an HTTP
`Range` request:

```rust
{{#include ../../examples/src/attachments.rs:range}}
```

- `range(Some(from), None)` reads from `from` to the end.
- `range(None, Some(n))` reads the **last** `n` bytes, as HTTP defines a range without a
  start.
- A `to` past the end is cut to the end. A `from` past the end fails with
  `Error::InvalidAttachmentRange`. `from` greater than `to` fails with
  `Error::InvalidArgument` before anything is sent.

`details.size` is the size of the whole attachment, not of the part read.

### Several attachments in one request

`GetAttachmentsOperation` takes a list of `AttachmentRequest`s (document ID and name) and
reads them in one round trip. Attachments that don't exist are left out of the result.

```rust
{{#include ../../examples/src/attachments.rs:get_many}}
```

The server first sends the details of every attachment it found, so `attachments()` is
available at once. `next()` then reads the contents one after the other, in the same order.
Each content comes back whole, in memory; to stream one large attachment, read it alone with
`GetAttachmentOperation`. Dropping the enumerator before the last content releases the
connection.

### An attachment of a revision

When revisions are enabled for a collection, each revision of a document keeps the
attachments the document had. To read one, ask for `AttachmentType::Revision` and pass the
revision's change vector:

```rust
{{#include ../../examples/src/attachments.rs:revision}}
```

A revision attachment without a change vector fails with `Error::InvalidArgument`. The
result is `None` when that revision had no such attachment.

## Checking that an attachment exists

`HeadAttachmentCommand` asks for an attachment's change vector without downloading it. It is a
raw command, sent through the request executor:

```rust
{{#include ../../examples/src/attachments.rs:exists}}
```

When you pass a change vector, the server answers "not modified" if it still matches, and the
result is `None`, as in C#. Pass `None` to always get the current change vector.

## Deleting an attachment

Deleting an attachment that doesn't exist succeeds. With a change vector, the delete only
happens if the attachment is unchanged; otherwise it fails with `Error::Concurrency`. Puts
take a change vector the same way.

```rust
{{#include ../../examples/src/attachments.rs:delete}}
```

### Deleting several at once

`DeleteAttachmentsOperation` takes a list of `AttachmentRequest`s, which may name
attachments of different documents. Attachments that don't exist are skipped. An empty list
is sent as is, as C# does, and deletes nothing.

```rust
{{#include ../../examples/src/attachments.rs:delete_many}}
```

## Remote attachments

A database can keep attachment content outside itself, in an Amazon S3 bucket or an Azure
Blob Storage container. You name each storage location (a *destination*) in the database's
remote-attachments configuration. An attachment stored with remote parameters stays in the
database until the time you give, after which a background task on the server uploads its
content to the named destination. The attachment keeps its name, hash and size, and reading
it works as before. Remote attachments need a license that includes them; without one, the
server answers `Error::LicenseLimit`.

The configuration types are in `ravendb_client::documents::attachments`, and the operations
that save and read it in `ravendb_client::documents::operations::attachments::remote`:

| Operation | What it does | Result |
|---|---|---|
| `ConfigureRemoteAttachmentsOperation` | saves the configuration, replacing the previous one | `ConfigureRemoteAttachmentsOperationResult` |
| `GetRemoteAttachmentsConfigurationOperation` | reads it | `Option<RemoteAttachmentsConfiguration>` |

Each destination has exactly one of S3 or Azure settings. `ConfigureRemoteAttachmentsOperation::new`
checks that, and that the check frequency, the batch size and the number of concurrent
uploads are positive when set, and returns `Error::InvalidOperation` otherwise. Destination
names are compared ignoring case. The settings' `Debug` output hides keys, secrets and
tokens.

```rust
{{#include ../../examples/src/attachments.rs:remote_config}}
```

To store an attachment for upload, give `PutAttachmentOperation` a
`RemoteAttachmentParameters` with the destination's name and the upload time (UTC). Reading
the attachment returns the same parameters in `AttachmentDetails::remote_parameters`; it is
`None` for content kept in the database.

```rust
{{#include ../../examples/src/attachments.rs:remote_put}}
```

`PutAttachmentOperation::from_parameters(id, StoreAttachmentParameters)` takes the name,
content, content type, change vector and remote parameters in one value, as C#'s
`StoreAttachmentParameters` does. In a session, `store_with_parameters` takes the same value
and stores the attachment with the next `save_changes`:

```rust
{{#include ../../examples/src/attachments.rs:remote_session}}
```

`DetailedDatabaseStatistics::count_of_remote_attachments` counts the attachments already
uploaded.

## In the session

`session.advanced().attachments()` returns `AttachmentsSessionOperations`. Each method that
takes a document id has a `_for` twin that takes a tracked entity's `Doc` handle instead.

### Storing, deleting, renaming, moving and copying

These calls only queue a command. Nothing is sent until `save_changes`, which sends the
commands in its batch, together with the session's document changes:

```rust
{{#include ../../examples/src/attachments.rs:session_store}}
```

- `store` and `store_for` take bytes (`Vec<u8>`, `Bytes`, a static slice, a `String`) or a
  `StreamBody`. `store_stream` takes a `tokio::io::AsyncRead`. See
  [Storing from a stream](#storing-from-a-stream).
- `store_with_parameters` (RavenDB 7.2) takes a `StoreAttachmentParameters`, such as one
  with remote parameters (see [remote attachments](#remote-attachments)). Its content is
  bytes or a `StreamBody` too. As in C#, the session ignores its change vector.
- `delete`, `rename`, `move_to` (`move` is a Rust keyword) and `copy` queue the other
  commands. Moving or copying an attachment onto itself does nothing.
- After `save_changes`, the batch results update the tracked documents' `@attachments`
  metadata and change vectors. A later change to the document saves without a conflict and
  keeps its attachments.

The session refuses commands that contradict each other before anything is sent, with
`Error::InvalidOperation`. Examples are storing an attachment twice, or deleting one that a
pending command stores or renames. The same goes for changing the attachments of a
document the session deletes. Deleting an attachment of such a document is the exception:
it does nothing, since the document's attachments go with it.

```rust
{{#include ../../examples/src/attachments.rs:session_change}}
```

### Storing from a stream

`store` and `store_for` take what `PutAttachmentOperation` takes: bytes or a `StreamBody`.
`store_stream` is the short form for a reader, such as an open file:

```rust
{{#include ../../examples/src/attachments.rs:session_store_stream}}
```

Storing a stream reads nothing. `save_changes` sends its batch as one multipart request:
the commands first, then the content of each attachment in turn. A stream is read in
chunks as the request gets to it, so a large attachment is never in memory as a whole.
Large content given as bytes is sent from your buffer, without a copy.

The commands part is compressed like any other request body, as the conventions say
(`use_http_compression` and `http_compression_algorithm`). Attachment content is sent as
it is.

A stream is read once, and three things follow from that:

- **Each attachment needs its own stream.** A save with two attachments that share a
  `StreamBody` fails with `Error::InvalidOperation` before anything is sent, and `store`
  refuses a `StreamBody` that another request already sent.
- **A batch fails over until one of its streams is read.** When the node is down, nothing
  was read, and the request executor sends the batch to the next node as usual. Once the
  first chunk of a stream has been read, the batch can't be sent again. A retry on another
  node then fails with `Error::InvalidOperation` instead of storing half an attachment.
- **A failed save can't be repeated with the same stream.** The session keeps its pending
  commands after a failed `save_changes`, but a stream that was read is gone, so saving
  again fails with the same error. Open a new session and store the attachment from a new
  stream (open the file again).

Store bytes when a save must survive a failover or be repeated. The C# client asks for a
seekable stream instead, and rewinds it for each attempt.

```rust
{{#include ../../examples/src/attachments.rs:session_stream_once}}
```

### Reading

`names` lists a tracked entity's attachments from its `@attachments` metadata, as of its
last load or save, without a request. `exists`, `get`, `get_range` and `get_revision` ask
the server, like the operations above, and count against the session's request limit:

```rust
{{#include ../../examples/src/attachments.rs:session_read}}
```

`get_many` reads several attachments in one request and returns the same
`AttachmentsEnumerator` as `GetAttachmentsOperation`. As in C#, it isn't counted as a
session request.

## Raw commands

Each operation builds a public command that you can also run with
`store.request_executor(None)?.execute(&mut command, None)`: `PutAttachmentCommand`,
`GetAttachmentCommand`, `GetAttachmentsCommand`, `DeleteAttachmentCommand`,
`DeleteAttachmentsCommand`, `ConfigureRemoteAttachmentsCommand` and
`GetRemoteAttachmentsConfigurationCommand`. They check
their arguments when created (a blank document ID or name is `Error::InvalidArgument`).

In a batch you build yourself (`SingleNodeBatchCommand`), `PutAttachmentCommandData` stores
an attachment. It takes bytes or a `StreamBody`, and the batch streams it as described in
[Storing from a stream](#storing-from-a-stream).

## Coming from C#

| C# | Rust |
|---|---|
| `new PutAttachmentOperation(id, name, stream, contentType, changeVector, remoteParameters)` | `PutAttachmentOperation::new(id, name, content).content_type(..).change_vector(..).remote_parameters(..)` |
| `new PutAttachmentOperation(id, new StoreAttachmentParameters(name, stream) { .. })` | `PutAttachmentOperation::from_parameters(id, StoreAttachmentParameters::new(name, content)?.content_type(..))` |
| `RemoteAttachmentsConfiguration.Destinations` (a case-insensitive dictionary) | `RemoteAttachmentsConfiguration::destinations` (an `IndexMap`), looked up ignoring case with `destination(name)` |
| `RemoteAttachmentsS3Settings.StorageClass` (`S3StorageClass?`) | `storage_class: Option<S3StorageClass>` |
| `new GetAttachmentOperation(id, name, type, changeVector, from, to)` | `GetAttachmentOperation::new(id, name).attachment_type(..).change_vector(..).range(from, to)` |
| `AttachmentResult.Stream`, disposed by the caller | `AttachmentResult::stream`, released when read or dropped |
| `IEnumerator<AttachmentEnumeratorResult>` of `GetAttachmentsOperation` | `AttachmentsEnumerator::next()`, contents as `Bytes` |
| `new GetAttachmentsOperation(requests, type)` | `GetAttachmentsOperation::new(requests).attachment_type(..)` |
| `ArgumentNullException` for a blank ID or name | `Error::InvalidArgument` |
| `InvalidAttachmentRangeException` | `Error::InvalidAttachmentRange` |
| `session.Advanced.Attachments.Store(entity, name, stream, contentType)` | `attachments().store_for(&doc, name, content, content_type)` with bytes or a `StreamBody`, or `store_stream` for a reader |
| `session.Advanced.Attachments.Store(id, StoreAttachmentParameters)` | `attachments().store_with_parameters(id, parameters)` |
| a seekable `Stream`, rewound for each attempt | a `StreamBody`, read once: no failover after it was read |
| `new PutAttachmentCommandData(id, name, stream, contentType, changeVector)` | `PutAttachmentCommandData::new(id, name, content, content_type, change_vector)` |
| `new PutAttachmentCommandData(id, name, stream, contentType, changeVector, remoteParameters)` | `PutAttachmentCommandData::new(..)?.with_remote_parameters(parameters)` |
| `Attachments.Move(...)` | `attachments().move_to(...)` |
| `Attachments.GetNames(entity)` | `attachments().names(&doc)` |
| `Attachments.GetAsync(IEnumerable<AttachmentRequest>)` | `attachments().get_many(requests)` |
