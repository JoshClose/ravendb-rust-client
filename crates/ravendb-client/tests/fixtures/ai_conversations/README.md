# Recorded AI agent conversations

Real wire traffic of AI agent conversation steps, recorded by the server tests in
`crates/ravendb-client/tests/ai_conversations.rs` against `ravendb/ravendb:7.2.11-ubuntu.24.04-x64`
(with a developer license: agents need one), the fake OpenAI-compatible model in
`tests/support/fake_model.rs` and the client's own `RunConversationOperation` and
`GetConversationMessagesOperation`. `tests/ai_conversation_fixtures.rs` checks the client
against them without a server: it reads every response, and builds every request again and
compares it.

## Re-recording

With a licensed 7.2 server (`ravendb-license.json` in the workspace root, or `RAVEN_License`):

```sh
RAVENDB_RECORD_FIXTURES=1 cargo test -p ravendb-client --features licensed-tests \
  --test ai_conversations -- --include-ignored
```

The test driver starts a container from the pinned image, or uses `RAVENDB_TEST_URL` (for
example a server from `cargo xtask test-server up`). The server must reach the test process
at `host.docker.internal` (set `RAVENDB_TEST_MODEL_HOST` otherwise). Each scenario's folder is
emptied and written again; nothing is written without `RAVENDB_RECORD_FIXTURES=1`.

The requests are what the client sent, captured by the request executor's `on_before_request`
event (`tests/support/conversations.rs`): the path includes the `raft-request-id` the request
executor appends. A turn with attachments has a streamed multipart body, which that event
can't read: its body is what a local socket received when the same turn was sent to it with
`use_http_compression` off (`tests/support/wire.rs`), so that the JSON parts are readable.
With the default conventions, the client compresses those two parts and gives each a
`Content-Encoding` header, as the C# client does; the server got the turn that way. The responses are the bytes the client read: only while recording, the
operations are sent wrapped so that their commands keep the response body.

Values that change with every recording: change vectors (the database id), `Elapsed`,
timestamps, the multipart boundary, and the database name in the error's `Url`. A new
scenario's files must also be added to `CHECKED` in `tests/ai_conversation_fixtures.rs`, with
tests that read them.

## Files

Each folder is one scenario (one test):

| File | What |
|---|---|
| `turn_<n>.request.json` | The step's request from the client: `method`, `path` (the database written as `{database}`) and `body`. With attachments, also `content_type` and `attachment_commands` (the second multipart part). The recorder sorts object keys; the client, like C#, writes `ActionResponses`, `ArtificialActions`, `CreationOptions`, `UserPrompt`, then `OutputOptions`. |
| `turn_<n>.request.multipart` | The multipart body of a step with attachments, as the client sends it with `use_http_compression` off: the body and the attachment commands (parts without headers, uncompressed), then one `Command-Type: AttachmentStream` part per attachment. |
| `turn_<n>.response.json` | The server's response body, byte for byte. |
| `turn_<n>.response.ndjson` | A streamed response, byte for byte: each line (ending with CRLF) is a JSON string with the next piece of the streamed property, and the last line is the result object, or the error object when the step failed after streaming started. |
| `model_exchanges.json` | Every call the server made to the fake model, in order: the request (`method`, `path`, `headers` with the port in `Host` written as `<port>`, the body parsed) and the fake model's response (`status`, `content_type`, `body`; a stream is the server-sent events as text). |
| `messages_<level>.json` | `GET /databases/{database}/ai/agent/conversation/messages` at `detailLevel` `Simple`, `Detailed` or `Full`, byte for byte. |
| `requests.json` | The messages requests (`method`, `path`), in order. |

| Scenario | Steps |
|---|---|
| `plain_answer` | One prompt; the model answers with JSON that matches the agent's sample object. |
| `action_round_trip` | The model calls the agent's `GetTemperature` action: step 1 returns an action request, step 2 sends the action's response and returns the answer. |
| `streaming` | One prompt with `streaming=true&streamPropertyPath=Answer`: the model streams, the server streams `Answer`. |
| `conversation_messages` | The messages of an action round trip at the three detail levels. |
| `query_tool` | The model calls a query tool; the server runs the query and calls the model again, in one step. |
| `query_tool_streaming` | The same, streamed: the model also streams its tool call. |
| `attachments` | A multipart step with a text and a PNG attachment; the messages afterwards (`Full`). |
| `plain_text` | `OutputOptions.NoSchema`: a string answer (step 1), then streamed with an empty property path (step 2). |
| `creation_options` | Creation options with two parameters (one not sent to the model), an expiration and a model-iteration limit; the messages afterwards (`Full`). |
| `output_options` | Output options for one step each: a sample object (step 1), an explicit schema (step 2), then empty options, which fall back to the agent's schema, with `debug=True` (step 3). |
| `cancel_pending_actions` | The model calls an action (step 1); step 2 sends a new prompt with `cancelPendingActionTools=True`, and the server answers the call as canceled. The messages afterwards (`Detailed`). |
| `stream_error_after_start` | The model's stream ends without complete JSON after part of the answer was streamed: the server reports the error in the stream's last line (status 200). |
