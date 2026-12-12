using Raven.Client.Documents;
using Raven.Client.Documents.Indexes.Vector;
using Raven.Client.Documents.Operations.AI;
using Raven.Client.Documents.Operations.AI.Agents;
using Raven.Client.Documents.Operations.ConnectionStrings;

// The AI area (7.2 only): AI connection strings and their settings, embeddings generation and
// GenAI tasks, AI agents, and their operations.
public static class Ai
{
    static AiConnectionString Cs(string name, AiModelType modelType, Action<AiConnectionString> settings)
    {
        var cs = new AiConnectionString { Name = name, Identifier = name, ModelType = modelType };
        settings(cs);
        return cs;
    }

    public static IEnumerable<(string, AiConnectionString)> ConnectionStrings() => new[]
    {
        ("open_ai", Cs("open-ai", AiModelType.Chat, cs => cs.OpenAiSettings = new OpenAiSettings("sk-key", "https://api.openai.com/v1", "gpt-4o-mini", organizationId: "org", projectId: "proj", temperature: 0.5, reasoningEffort: "low", seed: 7) { EnablePromptCache = true, EmbeddingsMaxConcurrentBatches = 2 })),
        ("open_ai_minimal", Cs("open-ai-min", AiModelType.TextEmbeddings, cs => cs.OpenAiSettings = new OpenAiSettings { ApiKey = "sk-key", Model = "text-embedding-3-small", Dimensions = 256 })),
        ("azure_open_ai", Cs("azure", AiModelType.TextEmbeddings, cs => cs.AzureOpenAiSettings = new AzureOpenAiSettings("key", "https://my.openai.azure.com/", "text-embedding-3-small", "embeddings", dimensions: 512))),
        ("ollama", Cs("ollama", AiModelType.Chat, cs => cs.OllamaSettings = new OllamaSettings("http://localhost:11434", "llama3.2") { Think = true, Temperature = 0.2 })),
        ("ollama_minimal", Cs("ollama-min", AiModelType.TextEmbeddings, cs => cs.OllamaSettings = new OllamaSettings("http://localhost:11434", "mxbai-embed-large"))),
        ("embedded", Cs("embedded", AiModelType.TextEmbeddings, cs => cs.EmbeddedSettings = new EmbeddedSettings())),
        ("google", Cs("google", AiModelType.TextEmbeddings, cs => cs.GoogleSettings = new GoogleSettings("text-embedding-004", "key", aiVersion: GoogleAIVersion.V1_Beta, dimensions: 768))),
        ("hugging_face", Cs("hugging-face", AiModelType.TextEmbeddings, cs => cs.HuggingFaceSettings = new HuggingFaceSettings("key", "sentence-transformers/all-MiniLM-L6-v2", "https://hf.example/"))),
        ("mistral_ai", Cs("mistral", AiModelType.TextEmbeddings, cs => cs.MistralAiSettings = new MistralAiSettings("mistral-embed", "key", "https://api.mistral.ai/v1"))),
        ("vertex", Cs("vertex", AiModelType.Chat, cs => cs.VertexSettings = new VertexSettings("gemini-2.0-flash", "{\"project_id\":\"p\"}", "us-central1", VertexAIVersion.V1))),
        ("anthropic", Cs("anthropic", AiModelType.Chat, cs => cs.AnthropicSettings = new AnthropicSettings("key", "claude-sonnet-4-5", maxOutputTokens: 4096, reasoningEffort: "medium") { EnablePromptCache = false, ApiVersion = "2023-06-01" })),
    };

    public static EmbeddingsGenerationConfiguration EmbeddingsFromPaths() => new()
    {
        Name = "Products embeddings",
        Identifier = "products-embeddings",
        ConnectionStringName = "open-ai-min",
        Collection = "Products",
        EmbeddingsPathConfigurations =
        [
            new EmbeddingPathConfiguration { Path = "Name", ChunkingOptions = new ChunkingOptions { ChunkingMethod = ChunkingMethod.PlainTextSplit, MaxTokensPerChunk = 128 } },
            new EmbeddingPathConfiguration { Path = "Description", ChunkingOptions = new ChunkingOptions { ChunkingMethod = ChunkingMethod.MarkDownSplitParagraphs, MaxTokensPerChunk = 256, OverlapTokens = 32, ContextPrefix = "Product: " } },
        ],
        Quantization = VectorEmbeddingType.Int8,
        ChunkingOptionsForQuerying = new ChunkingOptions { ChunkingMethod = ChunkingMethod.PlainTextSplit, MaxTokensPerChunk = 2048 },
    };

    public static EmbeddingsGenerationConfiguration EmbeddingsFromScript() => new()
    {
        Name = "categories",
        Identifier = "categories",
        ConnectionStringName = "open-ai-min",
        Collection = "Categories",
        MentorNode = "A",
        Disabled = true,
        // C#'s ToJson throws on null paths.
        EmbeddingsPathConfigurations = [],
        EmbeddingsTransformation = new EmbeddingsTransformation { Script = "embeddings.generate({ Name: this.Name });" },
        ChunkingOptionsForQuerying = new ChunkingOptions { ChunkingMethod = ChunkingMethod.HtmlStrip, MaxTokensPerChunk = 512 },
        EmbeddingsCacheExpiration = TimeSpan.FromDays(30),
        EmbeddingsCacheForQueryingExpiration = TimeSpan.FromHours(36),
        StoreChunkText = true,
    };

    public static GenAiConfiguration GenAi() => new()
    {
        Name = "Spam filter",
        Identifier = "spam-filter",
        ConnectionStringName = "open-ai",
        Collection = "Comments",
        GenAiTransformation = new GenAiTransformation { Script = "ai.genContext({ Text: this.Text });" },
        Prompt = "Is this spam?",
        SampleObject = "{\"Spam\": true}",
        UpdateScript = "this.Spam = $output.Spam;",
        MaxConcurrency = 2,
        EnableTracing = true,
        ExpirationInSec = 3600,
        Queries = [new AiAgentToolQuery("recent", "Recent comments", "from Comments where Author = $author") { ParametersSampleObject = "{\"author\": \"x\"}" }],
    };

    public static GenAiConfiguration GenAiMinimal() => new()
    {
        Name = "minimal",
        ConnectionStringName = "open-ai",
        Collection = "Comments",
        GenAiTransformation = new GenAiTransformation { Script = "ai.genContext(this);" },
        Prompt = "p",
        JsonSchema = "{\"type\":\"object\"}",
        UpdateScript = "u",
    };

    public static AiAgentConfiguration Agent() => new("Support agent", "open-ai", "You answer support questions.")
    {
        Identifier = "support-agent",
        SampleObject = "{\"Answer\": \"text\"}",
        Queries =
        [
            new AiAgentToolQuery("orders", "The customer's orders", "from Orders where Company = $company") { ParametersSchema = "{\"type\":\"object\"}", Options = new AiAgentToolQueryOptions { AllowModelQueries = false, AddToInitialContext = true } },
            new AiAgentToolQuery("products", "Products", "from Products"),
        ],
        Actions = [new AiAgentToolAction("escalate", "Escalate to a person") { ParametersSampleObject = "{\"reason\": \"text\"}" }],
        SubAgents = [new AiAgentToolSubAgent { Identifier = "billing-agent", Description = "Billing questions" }],
        Parameters =
        [
            new AiAgentParameter("company"),
            new AiAgentParameter("lang", "The user's language", sendToModel: true, AiAgentParameterPolicy.ForbidModelGeneration, AiAgentParameterValueType.String),
        ],
        ChatTrimming = new AiAgentChatTrimmingConfiguration(
            new AiAgentSummarizationByTokens { MaxTokensBeforeSummarization = 32768, MaxTokensAfterSummarization = 1024, ResultPrefix = "Summary: " },
            new AiAgentHistoryConfiguration(TimeSpan.FromDays(7))),
        MaxModelIterationsPerCall = 5,
    };

    public static AiAgentConfiguration AgentDefaults() => new("Minimal", "open-ai", "Be brief.") { OutputSchema = "{\"type\":\"object\"}" };

    public sealed class Answer
    {
        public string Text { get; set; }
        public int Confidence { get; set; }
    }

    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;

        // ---------------------------------------------------------------- connection strings
        foreach (var (name, value) in ConnectionStrings())
        {
            fx.Serialized($"{name}_serialized", value);
            fx.Dynamic($"{name}_to_json", value.ToJson());
        }
        await fx.Case("put_connection_string", () => new PutConnectionStringOperation<AiConnectionString>(ConnectionStrings().First().Item2).GetCommand(c, ctx));
        await fx.Case("remove_connection_string", () => new RemoveConnectionStringOperation<AiConnectionString>(ConnectionStrings().First().Item2).GetCommand(c, ctx));

        // ---------------------------------------------------------------- tasks
        fx.Serialized("embeddings_paths_serialized", EmbeddingsFromPaths());
        fx.Dynamic("embeddings_paths_to_json", EmbeddingsFromPaths().ToJson());
        fx.Serialized("embeddings_script_serialized", EmbeddingsFromScript());
        fx.Dynamic("embeddings_script_to_json", EmbeddingsFromScript().ToJson());
        fx.Serialized("gen_ai_serialized", GenAi());
        fx.Dynamic("gen_ai_to_json", GenAi().ToJson());
        fx.Serialized("gen_ai_minimal_serialized", GenAiMinimal());
        fx.Dynamic("gen_ai_minimal_to_json", GenAiMinimal().ToJson());

        await fx.Case("add_embeddings_generation", () => new AddEmbeddingsGenerationOperation(EmbeddingsFromPaths()).GetCommand(c, ctx));
        await fx.Case("update_embeddings_generation", () => new UpdateEmbeddingsGenerationOperation(12, EmbeddingsFromPaths()).GetCommand(c, ctx));
        await fx.Case("update_embeddings_generation_reset", () => new UpdateEmbeddingsGenerationOperation(12, EmbeddingsFromScript(), reset: true).GetCommand(c, ctx));
        await fx.Case("add_gen_ai", () => new AddGenAiOperation(GenAi()).GetCommand(c, ctx));
        await fx.Case("add_gen_ai_from_change_vector", () => new AddGenAiOperation(GenAiMinimal(), StartingPointChangeVector.From("A:12-abc/def")).GetCommand(c, ctx));
        await fx.Case("add_gen_ai_beginning_of_time", () => new AddGenAiOperation(GenAiMinimal(), StartingPointChangeVector.BeginningOfTime).GetCommand(c, ctx));
        await fx.Case("update_gen_ai", () => new UpdateGenAiOperation(13, GenAi()).GetCommand(c, ctx));
        await fx.Case("update_gen_ai_reset", () => new UpdateGenAiOperation(13, GenAi(), StartingPointChangeVector.LastDocument, reset: true).GetCommand(c, ctx));

        // ---------------------------------------------------------------- agents
        fx.Serialized("agent_serialized", Agent());
        fx.Dynamic("agent_to_json", Agent().ToJson());
        fx.Serialized("agent_defaults_serialized", AgentDefaults());
        fx.Dynamic("agent_defaults_to_json", AgentDefaults().ToJson());

        await fx.Case("add_or_update_agent", () => new AddOrUpdateAiAgentOperation(Agent()).GetCommand(c, ctx));
        await fx.Case("add_or_update_agent_sample_type", () =>
        {
            var agent = new AiAgentConfiguration("Typed", "open-ai", "Answer.");
            return new AddOrUpdateAiAgentOperation(agent, new Answer { Text = "text", Confidence = 1 }).GetCommand(c, ctx);
        });
        await fx.Case("add_or_update_agent_without_schema", () => new AddOrUpdateAiAgentOperation(new AiAgentConfiguration("No schema", "open-ai", "Answer.")).GetCommand(c, ctx));
        await fx.Case("get_agents", () => new GetAiAgentsOperation().GetCommand(c, ctx));
        await fx.Case("get_agent", () => new GetAiAgentsOperation("support agent/ü").GetCommand(c, ctx));
        await fx.Case("delete_agent", () => new DeleteAiAgentOperation("support agent/ü").GetCommand(c, ctx));
    }
}
