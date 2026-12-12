# AI integrations

> **RavenDB 7.2 only.** These types exist in the `7.2.x` series of the crate, not in `6.2.x`.

RavenDB 7.2 can call AI models for you: it keeps embeddings of your documents up to date,
runs a model over documents and writes the answers back (GenAI tasks), and hosts AI agents
that answer questions with the help of queries you define. All of it is configured with
maintenance operations in `documents::operations::ai` (C#'s
`Raven.Client.Documents.Operations.AI`), plus `store.ai()` for agents.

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

> **Not yet ported:** conversations with an agent (C#'s `store.AI.Conversation(...)`) and
> reading their messages. Configure agents here and talk to them from another client until
> then.

## Differences from C#

- C#'s settings classes have constructors with optional parameters; in Rust, `new` takes the
  required values and the rest are public fields.
- `EmbeddingsCacheExpiration` and the other `TimeSpan` properties are
  `std::time::Duration`.
- `AddOrUpdateAiAgentOperation::with_sample` takes any `Serialize` value; C# takes an
  instance of the schema type.
