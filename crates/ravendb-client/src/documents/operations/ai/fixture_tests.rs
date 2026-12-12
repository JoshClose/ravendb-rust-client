//! The AI types and operations against `tests/fixtures/ongoing_tasks/ai.json`, captured from
//! `RavenDB.Client` 7.2.11 (generator: `Ai.cs`); the inputs of each case are repeated here.
//!
//! `{name}_serialized` is what the operations send (C#'s default serializer, exactly);
//! `{name}_to_json` is C#'s `ToJson()`, the form the server answers with, which must read back
//! to the same value.

use super::agents::{
    AddOrUpdateAiAgentOperation, AiAgentChatTrimmingConfiguration, AiAgentConfiguration,
    AiAgentHistoryConfiguration, AiAgentParameter, AiAgentParameterPolicy,
    AiAgentParameterValueType, AiAgentSummarizationByTokens, AiAgentToolAction, AiAgentToolQuery,
    AiAgentToolQueryOptions, AiAgentToolSubAgent, DeleteAiAgentOperation, GetAiAgentsOperation,
};
use super::*;
use crate::documents::StartingPointChangeVector;
use crate::documents::indexes::vector::VectorEmbeddingType;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::connection_strings::{
    PutConnectionStringOperation, RemoveConnectionStringOperation,
};
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};
use crate::exceptions::Error;
use serde::de::DeserializeOwned;
use std::fmt::Debug;
use std::time::Duration;

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/ai.json");

fn some(value: &str) -> Option<String> {
    Some(value.to_owned())
}

fn connection_strings() -> Vec<(&'static str, AiConnectionString)> {
    let cs = |name: &str, model_type| AiConnectionString::new(name, model_type);
    let mut open_ai = OpenAiSettings::new("sk-key", "https://api.openai.com/v1", "gpt-4o-mini");
    open_ai.organization_id = some("org");
    open_ai.project_id = some("proj");
    open_ai.temperature = Some(0.5);
    open_ai.reasoning_effort = some("low");
    open_ai.seed = Some(7);
    open_ai.enable_prompt_cache = Some(true);
    open_ai.embeddings_max_concurrent_batches = Some(2);
    let open_ai_minimal = OpenAiSettings {
        api_key: some("sk-key"),
        model: some("text-embedding-3-small"),
        dimensions: Some(256),
        ..OpenAiSettings::default()
    };
    let mut azure = AzureOpenAiSettings::new(
        "key",
        "https://my.openai.azure.com/",
        "text-embedding-3-small",
        "embeddings",
    );
    azure.dimensions = Some(512);
    let mut ollama = OllamaSettings::new("http://localhost:11434", "llama3.2");
    ollama.think = Some(true);
    ollama.temperature = Some(0.2);
    let mut google = GoogleSettings::new("text-embedding-004", "key");
    google.ai_version = Some(GoogleAiVersion::V1Beta);
    google.dimensions = Some(768);
    let mut hugging_face =
        HuggingFaceSettings::new("key", "sentence-transformers/all-MiniLM-L6-v2");
    hugging_face.endpoint = some("https://hf.example/");
    let mut vertex =
        VertexSettings::new("gemini-2.0-flash", "{\"project_id\":\"p\"}", "us-central1");
    vertex.ai_version = Some(VertexAiVersion::V1);
    let mut anthropic = AnthropicSettings::new("key", "claude-sonnet-4-5");
    anthropic.max_output_tokens = Some(4096);
    anthropic.reasoning_effort = some("medium");
    anthropic.enable_prompt_cache = Some(false);
    anthropic.api_version = some("2023-06-01");

    vec![
        (
            "open_ai",
            cs("open-ai", AiModelType::Chat).with_open_ai(open_ai),
        ),
        (
            "open_ai_minimal",
            cs("open-ai-min", AiModelType::TextEmbeddings).with_open_ai(open_ai_minimal),
        ),
        (
            "azure_open_ai",
            cs("azure", AiModelType::TextEmbeddings).with_azure_open_ai(azure),
        ),
        (
            "ollama",
            cs("ollama", AiModelType::Chat).with_ollama(ollama),
        ),
        (
            "ollama_minimal",
            cs("ollama-min", AiModelType::TextEmbeddings).with_ollama(OllamaSettings::new(
                "http://localhost:11434",
                "mxbai-embed-large",
            )),
        ),
        (
            "embedded",
            cs("embedded", AiModelType::TextEmbeddings).with_embedded(EmbeddedSettings::new()),
        ),
        (
            "google",
            cs("google", AiModelType::TextEmbeddings).with_google(google),
        ),
        (
            "hugging_face",
            cs("hugging-face", AiModelType::TextEmbeddings).with_hugging_face(hugging_face),
        ),
        (
            "mistral_ai",
            cs("mistral", AiModelType::TextEmbeddings).with_mistral_ai(MistralAiSettings::new(
                "mistral-embed",
                "key",
                "https://api.mistral.ai/v1",
            )),
        ),
        (
            "vertex",
            cs("vertex", AiModelType::Chat).with_vertex(vertex),
        ),
        (
            "anthropic",
            cs("anthropic", AiModelType::Chat).with_anthropic(anthropic),
        ),
    ]
}

fn embeddings_from_paths() -> EmbeddingsGenerationConfiguration {
    let mut description = ChunkingOptions::new(ChunkingMethod::MarkDownSplitParagraphs, 256);
    description.overlap_tokens = 32;
    description.context_prefix = some("Product: ");
    let mut config =
        EmbeddingsGenerationConfiguration::new("Products embeddings", "open-ai-min", "Products")
            .with_path(EmbeddingPathConfiguration::new(
                "Name",
                ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 128),
            ))
            .with_path(EmbeddingPathConfiguration::new("Description", description));
    config.identifier = some("products-embeddings");
    config.quantization = VectorEmbeddingType::Int8;
    config.chunking_options_for_querying =
        Some(ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 2048));
    config
}

fn embeddings_from_script() -> EmbeddingsGenerationConfiguration {
    let mut config =
        EmbeddingsGenerationConfiguration::new("categories", "open-ai-min", "Categories")
            .with_transformation(EmbeddingsTransformation::new(
                "embeddings.generate({ Name: this.Name });",
            ));
    config.mentor_node = some("A");
    config.disabled = true;
    config.embeddings_path_configurations = Some(Vec::new());
    config.chunking_options_for_querying =
        Some(ChunkingOptions::new(ChunkingMethod::HtmlStrip, 512));
    config.embeddings_cache_expiration = Duration::from_secs(30 * 24 * 3600);
    config.embeddings_cache_for_querying_expiration = Duration::from_secs(36 * 3600);
    config.store_chunk_text = true;
    config
}

fn gen_ai() -> GenAiConfiguration {
    let mut config = GenAiConfiguration::new("Spam filter", "open-ai", "Comments");
    config.identifier = some("spam-filter");
    config.gen_ai_transformation = Some(GenAiTransformation::new(
        "ai.genContext({ Text: this.Text });",
    ));
    config.prompt = some("Is this spam?");
    config.sample_object = some("{\"Spam\": true}");
    config.update_script = some("this.Spam = $output.Spam;");
    config.max_concurrency = 2;
    config.enable_tracing = true;
    config.expiration_in_sec = Some(3600);
    let mut query = AiAgentToolQuery::new(
        "recent",
        "Recent comments",
        "from Comments where Author = $author",
    );
    query.parameters_sample_object = some("{\"author\": \"x\"}");
    config.queries = vec![query];
    config
}

fn gen_ai_minimal() -> GenAiConfiguration {
    let mut config = GenAiConfiguration::new("minimal", "open-ai", "Comments");
    // C#'s object initializer leaves the identifier unset.
    config.identifier = None;
    config.gen_ai_transformation = Some(GenAiTransformation::new("ai.genContext(this);"));
    config.prompt = some("p");
    config.json_schema = some("{\"type\":\"object\"}");
    config.update_script = some("u");
    config
}

fn agent() -> AiAgentConfiguration {
    let mut agent =
        AiAgentConfiguration::new("Support agent", "open-ai", "You answer support questions.");
    agent.identifier = some("support-agent");
    agent.sample_object = some("{\"Answer\": \"text\"}");
    let mut orders = AiAgentToolQuery::new(
        "orders",
        "The customer's orders",
        "from Orders where Company = $company",
    );
    orders.parameters_schema = some("{\"type\":\"object\"}");
    orders.options = Some(AiAgentToolQueryOptions {
        allow_model_queries: Some(false),
        add_to_initial_context: Some(true),
    });
    agent.queries = vec![
        orders,
        AiAgentToolQuery::new("products", "Products", "from Products"),
    ];
    let mut escalate = AiAgentToolAction::new("escalate", "Escalate to a person");
    escalate.parameters_sample_object = some("{\"reason\": \"text\"}");
    agent.actions = vec![escalate];
    agent.sub_agents = vec![AiAgentToolSubAgent::new(
        "billing-agent",
        "Billing questions",
    )];
    let mut lang = AiAgentParameter::with_description("lang", "The user's language");
    lang.send_to_model = Some(true);
    lang.policy = AiAgentParameterPolicy::ForbidModelGeneration;
    lang.value_type = AiAgentParameterValueType::String;
    agent.parameters = vec![AiAgentParameter::new("company"), lang];
    agent.chat_trimming = Some(
        AiAgentChatTrimmingConfiguration::summarize_by_tokens(AiAgentSummarizationByTokens {
            max_tokens_before_summarization: Some(32768),
            max_tokens_after_summarization: Some(1024),
            result_prefix: some("Summary: "),
            ..AiAgentSummarizationByTokens::default()
        })
        .with_history(AiAgentHistoryConfiguration::new(Duration::from_secs(
            7 * 24 * 3600,
        ))),
    );
    agent.max_model_iterations_per_call = Some(5);
    agent
}

fn agent_defaults() -> AiAgentConfiguration {
    let mut agent = AiAgentConfiguration::new("Minimal", "open-ai", "Be brief.");
    agent.output_schema = some("{\"type\":\"object\"}");
    agent
}

/// `{name}_serialized` is exactly what `value` serializes to, and both forms read back to
/// `value`.
fn check_dto<T>(fixtures: &Fixtures, name: &str, value: &T)
where
    T: serde::Serialize + DeserializeOwned + PartialEq + Debug,
{
    let serialized_case = format!("{name}_serialized");
    fixtures.assert_json(&serialized_case, value);
    let serialized: T = serde_json::from_str(fixtures.json(&serialized_case)).unwrap();
    assert_eq!(&serialized, value, "{serialized_case}: read back");
    let to_json_case = format!("{name}_to_json");
    let to_json: T = serde_json::from_str(fixtures.json(&to_json_case)).unwrap();
    assert_eq!(&to_json, value, "{to_json_case}: read back");
}

#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct Answer {
    text: String,
    confidence: i32,
}

#[test]
fn ai_matches_csharp() {
    let fixtures = Fixtures::new(FIXTURES);

    let connection_strings = connection_strings();
    for (name, value) in &connection_strings {
        check_dto(&fixtures, name, value);
    }
    let open_ai = connection_strings[0].1.clone();
    fixtures.check(
        "put_connection_string",
        &maintenance(PutConnectionStringOperation::new(open_ai.clone())),
    );
    fixtures.check(
        "remove_connection_string",
        &maintenance(RemoveConnectionStringOperation::new(open_ai)),
    );

    check_dto(&fixtures, "embeddings_paths", &embeddings_from_paths());
    check_dto(&fixtures, "embeddings_script", &embeddings_from_script());
    check_dto(&fixtures, "gen_ai", &gen_ai());
    check_dto(&fixtures, "gen_ai_minimal", &gen_ai_minimal());

    fixtures.check(
        "add_embeddings_generation",
        &maintenance(AddEmbeddingsGenerationOperation::new(
            embeddings_from_paths(),
        )),
    );
    fixtures.check(
        "update_embeddings_generation",
        &maintenance(UpdateEmbeddingsGenerationOperation::new(
            12,
            embeddings_from_paths(),
        )),
    );
    fixtures.check(
        "update_embeddings_generation_reset",
        &maintenance(
            UpdateEmbeddingsGenerationOperation::new(12, embeddings_from_script()).reset(true),
        ),
    );
    fixtures.check("add_gen_ai", &maintenance(AddGenAiOperation::new(gen_ai())));
    fixtures.check(
        "add_gen_ai_from_change_vector",
        &maintenance(AddGenAiOperation::new(gen_ai_minimal()).starting_point(
            StartingPointChangeVector::from_change_vector("A:12-abc/def"),
        )),
    );
    fixtures.check(
        "add_gen_ai_beginning_of_time",
        &maintenance(
            AddGenAiOperation::new(gen_ai_minimal())
                .starting_point(StartingPointChangeVector::beginning_of_time()),
        ),
    );
    fixtures.check(
        "update_gen_ai",
        &maintenance(UpdateGenAiOperation::new(13, gen_ai())),
    );
    fixtures.check(
        "update_gen_ai_reset",
        &maintenance(
            UpdateGenAiOperation::new(13, gen_ai())
                .starting_point(StartingPointChangeVector::last_document())
                .reset(true),
        ),
    );

    check_dto(&fixtures, "agent", &agent());
    check_dto(&fixtures, "agent_defaults", &agent_defaults());

    fixtures.check(
        "add_or_update_agent",
        &maintenance(AddOrUpdateAiAgentOperation::new(agent())),
    );
    let typed =
        AddOrUpdateAiAgentOperation::new(AiAgentConfiguration::new("Typed", "open-ai", "Answer."))
            .with_sample(&Answer {
                text: "text".to_owned(),
                confidence: 1,
            })
            .unwrap();
    fixtures.check("add_or_update_agent_sample_type", &maintenance(typed));
    let error = AddOrUpdateAiAgentOperation::new(AiAgentConfiguration::new(
        "No schema",
        "open-ai",
        "Answer.",
    ))
    .get_command(&Default::default())
    .unwrap_err();
    let expected = fixtures.error("add_or_update_agent_without_schema");
    assert!(
        matches!(&error, Error::InvalidArgument { message } if expected.ends_with(message.as_str())),
        "{error:?} vs {expected}"
    );
    fixtures.check("get_agents", &maintenance(GetAiAgentsOperation::new()));
    fixtures.check(
        "get_agent",
        &maintenance(GetAiAgentsOperation::by_identifier("support agent/ü").unwrap()),
    );
    fixtures.check(
        "delete_agent",
        &maintenance(DeleteAiAgentOperation::new("support agent/ü").unwrap()),
    );

    fixtures.assert_all_checked();
}
