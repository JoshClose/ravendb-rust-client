# Recorded AI agent conversations

Real wire traffic of AI agent conversation steps, recorded by the server tests in
`crates/ravendb-client/tests/ai_conversations.rs` against `ravendb/ravendb:7.2.11-ubuntu.24.04-x64`
(with a developer license: agents need one) and the fake OpenAI-compatible model in
`tests/support/fake_model.rs`. Use them to check the client's conversation commands against
what the server really sends and answers.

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

Values that change with every recording: change vectors (the database id), `Elapsed`,
timestamps, and the database name in the error's `Url`.

## Files

Each folder is one scenario (one test):

| File | What |
|---|---|
| `turn_<n>.request.json` | The step's request from the client: `method`, `path` (the database written as `{database}`) and `body`, the request C#'s `RunConversationOperation` sends. With attachments, also `content_type` and `attachment_commands` (the second multipart part). The recorder sorts object keys; C# writes `ActionResponses`, `ArtificialActions`, `CreationOptions`, `UserPrompt`, then `OutputOptions`. |
| `turn_<n>.request.multipart` | The raw multipart body of a step with attachments: the body, the attachment commands, then one `Command-Type: AttachmentStream` part per attachment. |
| `turn_<n>.response.json` | The server's response body, byte for byte. |
| `turn_<n>.response.ndjson` | A streamed response, byte for byte: each line (ending with CRLF) is a JSON string with the next piece of the streamed property, and the last line is the result object, or the error object when the step failed after streaming started. |
| `model_exchanges.json` | Every call the server made to the fake model, in order: the request (`method`, `path`, `headers` with the port in `Host` written as `<port>`, the body parsed) and the fake model's response (`status`, `content_type`, `body`; a stream is the server-sent events as text). |
| `messages_<level>.json` | `GET /databases/{database}/ai/agent/conversation/messages` at `detailLevel` `Simple`, `Detailed` or `Full`, byte for byte (`requests.json` has the paths). |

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
| `stream_error_after_start` | The model's stream ends without complete JSON after part of the answer was streamed: the server reports the error in the stream's last line (status 200). |
