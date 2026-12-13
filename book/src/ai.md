# AI integrations

> **RavenDB 7.2 only.** These types exist in the `7.2.x` series of the crate, not in `6.2.x`.

RavenDB 7.2 can call AI models for you: it keeps embeddings of your documents up to date,
runs a model over documents and writes the answers back (GenAI tasks), and hosts AI agents
that answer questions with the help of queries you define. All of it is configured with
maintenance operations in `documents::operations::ai` (C#'s
`Raven.Client.Documents.Operations.AI`), plus `store.ai()` for agents and conversations with
them.

| Type | What it is |
|---|---|
| `AiConnectionString` | which model to call, and how |
| `EmbeddingsGenerationConfiguration` | a task that embeds documents of a collection |
| `GenAiConfiguration` | a task that sends documents to a chat model and applies its answers |
| `agents::AiAgentConfiguration` | an agent: a chat model, a system prompt, and the queries and actions it may use |

## Connection strings

An AI connection string names one provider: OpenAI or a compatible service
(`OpenAiSettings`), Azure OpenAI, Ollama, Google AI, Vertex AI, Hugging Face, Mistral AI,
Anthropic, or the model embedded in the server (`EmbeddedSettings`, for embeddings only). Its
`model_type` says whether it serves embeddings (`TextEmbeddings`) or chat (`Chat`):

```rust
{{#include ../examples/src/ai.rs:connection_strings}}
```

`AiConnectionString::new` uses the name as the identifier too. Identifiers are what tasks,
queries and the server's metrics refer to; they may hold only lowercase letters, digits and
single hyphens. API keys print as `***` in `Debug` output.

## Embeddings generation

An embeddings generation task watches a collection and stores embeddings of the document
paths you name, or of the text a script passes to `embeddings.generate(...)`. Long text is
split into chunks first:

```rust
{{#include ../examples/src/ai.rs:embeddings}}
```

- `quantization` picks how the embeddings are stored (`Single`, `Int8` or `Binary`).
- `chunking_options_for_querying` is how search terms are split when a vector search uses
  the task.
- `UpdateEmbeddingsGenerationOperation` replaces the configuration; `.reset(true)` makes the
  task embed every document again.
- `validate` reports, as the server will, what is wrong with a configuration before you send
  it.

## GenAI tasks

A GenAI task sends each document of a collection, shaped by its script, to a chat model with
your prompt, and runs an update script with the model's answer:

```rust
{{#include ../examples/src/ai.rs:gen_ai}}
```

The answer's shape comes from a `sample_object` or a `json_schema`; one of them is required.
`StartingPointChangeVector` picks where the task starts: the last document
(`last_document()`, the default when adding), the beginning (`beginning_of_time()`), or a
change vector. `UpdateGenAiOperation` keeps the task where it is unless you give it a
starting point or `.reset(true)`.

## AI agents

An agent is a stored configuration: a chat connection string, a system prompt, the shape of
its answers, and the queries and actions the model may ask for. Parameters are values each
conversation passes to the queries, so the model can't read or change them:

```rust
{{#include ../examples/src/ai.rs:agents}}
```

`store.ai()` (C#'s `store.AI`) creates, reads, lists and deletes agents;
`AddOrUpdateAiAgentOperation`, `GetAiAgentsOperation` and `DeleteAiAgentOperation` are the
operations behind it. `create_agent_with_sample` serializes a value of your answer type as
the sample object.

## Conversations

`store.ai().conversation(...)` (C#'s `store.AI.Conversation`) opens a conversation with an
agent. It keeps the conversation's id, change vector and pending actions between turns. Each
`run` sends what you added since the last turn (a prompt, action responses, attachments) and
returns an `AiAnswer`: the answer as your type, a status, the turn's token usage and how long
it took.

```rust
{{#include ../examples/src/ai.rs:conversation}}
```

- A conversation id ending with `/` starts a new conversation with an id the server makes
  up; one ending with `|` gets the next identity (`chats/1`, `chats/2`, ...). `id()` returns
  the real id after the first turn.
- The creation options hold the values of the agent's parameters and how long the
  conversation is kept (`expiration_in_sec`).
- The answer's type is anything that deserializes from the agent's output, or `String` for
  plain text: `run::<String>()` asks the model for an answer without a schema.
  `run_with_sample`, `run_with_output_schema` and `run_with_schema` set the answer's shape for
  one turn. An output schema is what the server gives the model as its `json_schema`, so it
  is OpenAI's form, with a `name` and the `schema`.
- `run` with nothing new to send after a finished turn returns `Done` without a request.
- Every turn sends the conversation's change vector. If the conversation changed elsewhere
  the turn fails with `Error::Concurrency`, and the conversation takes the actual change
  vector, so you can run again.
- `add_attachment` attaches a file to the conversation for the model to read, and
  `copy_attachment_from` copies one from a document. The content is bytes or a
  `StreamBody`, which is read while the turn is sent and only once (see
  [Storing from a stream](document-extensions/attachments.md#storing-from-a-stream)).
  `add_artificial_action_with_response` adds a tool call and its result as if the model had
  made the call, to give it facts without a round trip.

### Handling actions

When the model asks for one of the agent's actions, the turn stops and waits for your
response. Register a handler for the action with `handle`: `run` calls it with the action's
arguments, sends what it returns to the model, and goes on until the model answers.

```rust
{{#include ../examples/src/ai.rs:handle}}
```

A handler is a closure that returns a future, and it can be called again for each request,
so it owns what it uses (here a clone of the store). The arguments are read from the
model's JSON into your type; take a `String` to get them as they are. A returned `String`
goes to the model as it is, and other values go as JSON. `handle_with_request` also gets the
request, with its tool id, and `handle_without_arguments` is for actions with no
parameters.

When a handler returns an error, the error's text goes to the model as the action's
response, so the model can try something else. To stop the run instead, set
`.error_strategy(AiHandleErrorStrategy::RaiseImmediately)` on what `handle` returns: `run`
then fails with `Error::Callback`.

To answer later, register a receiver with `receive` instead. A receiver gets the request but
sends nothing, so the run returns `ActionRequired`. `required_actions()` lists what the
model asked for. Add the responses with `add_action_response` and run again:

```rust
{{#include ../examples/src/ai.rs:receive}}
```

A receiver can also answer straight away: `conversation.responder()` returns a handle that
adds responses, which the receiver's closure can own. An action with no handler fails the
run, unless `on_unhandled_action` sets a handler for those.

### Streaming

`stream` runs a turn like `run` and passes one property of the answer to a callback as the
model writes it. The property should be a string, ideally the first one of the answer:

```rust
{{#include ../examples/src/ai.rs:streaming}}
```

The property is named by its path in the answer's JSON. For a `String` answer, pass `""` to
stream the whole text. If the callback returns an error, the turn stops with
`Error::Callback`. `stream_with_sample` and `stream_with_schema` set the answer's shape as
the `run_with_` methods do.

### Reading messages

`conversation_messages` returns a conversation's messages, or `None` if there is no such
conversation. `conversation_messages_with_options` picks a page (before or after a time, a
page size) and how much detail to include. `Detailed` and `Full` add the system prompt and
the tool calls with their results:

```rust
{{#include ../examples/src/ai.rs:messages}}
```

`RunConversationOperation` and `GetConversationMessagesOperation` are the operations behind
these, if you want to send a turn yourself.

In `ravendb_client::blocking`, a conversation has the same methods, and handlers are plain
closures that return a `Result`. Each call runs on a thread of its own, outside the store's
runtime, so a handler can use the blocking API. Stream callbacks run inside the runtime and
must not use the blocking API.

## Differences from C#

- C#'s settings classes have constructors with optional parameters; in Rust, `new` takes the
  required values and the rest are public fields.
- `EmbeddingsCacheExpiration` and the other `TimeSpan` properties are
  `std::time::Duration`.
- `AddOrUpdateAiAgentOperation::with_sample` takes any `Serialize` value; C# takes an
  instance of the schema type.
- A conversation is the `AiConversation` struct, not an interface
  (`IAiConversationOperations`). C#'s synchronous and asynchronous handler overloads are one
  async closure. Receivers answer through an `AiActionResponder` instead of capturing the
  conversation. The `aiHandleError` parameter is `.error_strategy(...)`.
- C# throws on a handler's exception with `RaiseImmediately`; Rust returns
  `Error::Callback`, with the handler's error as its source. The error text the model gets
  lists the error and its sources but not type names, which Rust errors don't have.
- There are no `CancellationToken` parameters: drop the future to cancel a run.
- `OnUnhandledAction` is a method that sets one handler, not an event.
