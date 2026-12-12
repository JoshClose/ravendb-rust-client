//! AI integrations against a live server (7.2): AI connection strings, embeddings generation
//! and GenAI tasks, and AI agents.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Documents/Operations/
//! AiAgentTest.ts` (canCreateAiAgent, canUpdateAiAgent, canListAndDeleteAiAgent,
//! cannotCreateAgentWithoutSchemaOrSampleObject), `EmbeddingsGenerationEtlTest.ts` (adding a
//! path-based and a script-based task, updating one, its ongoing task info, and updating it
//! from that info) and `GenAiEtlTest.ts` (canAddGenAiEtlTask,
//! canUpdateGenAiEtlTaskAndChangeStartingPoint,
//! canUpdateGenAiEtlTaskUsingConfigurationFromOngoingTaskInfo,
//! cannotCreateGenAiEtlWithoutSchemaOrSampleObject). The connection string round trips follow
//! the Python client's `test_azure_service_bus_connection_string.py` (MIT).
//!
//! No model is called: the tasks and agents are only stored. AI integrations need a license;
//! the tests skip (with a note) when the server answers with a `LicenseLimitException`.

use ravendb_client::documents::StartingPointChangeVector;
use ravendb_client::documents::indexes::vector::VectorEmbeddingType;
use ravendb_client::documents::operations::ai::agents::{
    AddOrUpdateAiAgentOperation, AiAgentConfiguration, AiAgentParameter, AiAgentToolQuery,
};
use ravendb_client::documents::operations::ai::{
    AddEmbeddingsGenerationOperation, AddGenAiOperation, AiConnectionString, AiModelType,
    ChunkingMethod, ChunkingOptions, EmbeddedSettings, EmbeddingPathConfiguration,
    EmbeddingsGenerationConfiguration, EmbeddingsTransformation, GenAiConfiguration,
    GenAiTransformation, OllamaSettings, OpenAiSettings, UpdateEmbeddingsGenerationOperation,
    UpdateGenAiOperation,
};
use ravendb_client::documents::operations::connection_strings::{
    ConnectionStringType, GetConnectionStringsOperation, PutConnectionStringOperation,
    RemoveConnectionStringOperation,
};
use ravendb_client::documents::operations::etl::queue::{
    AmazonSqsConnectionSettings, AmazonSqsCredentials, AzureServiceBusConnectionSettings,
    AzureServiceBusEntraId, QueueBrokerType, QueueConnectionString,
};
use ravendb_client::documents::operations::etl::snowflake::SnowflakeConnectionString;
use ravendb_client::documents::operations::ongoing_tasks::{
    GetOngoingTaskInfoOperation, OngoingTask, OngoingTaskType,
};
use ravendb_client::prelude::*;
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// `Ok(None)` (after a note) when the server's license doesn't allow AI integrations.
fn licensed<T>(result: ravendb_client::Result<T>) -> ravendb_client::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a test: the server's license doesn't allow AI integrations");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// A chat connection string to a model that is never called.
async fn put_chat_connection_string(store: &DocumentStore, name: &str) -> TestResult {
    let connection_string = AiConnectionString::new(name, AiModelType::Chat)
        .with_identifier("openai-test")
        .with_open_ai(OpenAiSettings::new(
            "test-api-key",
            "https://api.openai.example",
            "gpt-test",
        ));
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;
    Ok(())
}

/// An embeddings connection string to the server's embedded model.
async fn put_embeddings_connection_string(store: &DocumentStore, name: &str) -> TestResult {
    let connection_string = AiConnectionString::new(name, AiModelType::TextEmbeddings)
        .with_embedded(EmbeddedSettings::new());
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn ai_snowflake_and_new_queue_connection_strings_round_trip() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();

    let mut ollama = OllamaSettings::new("http://localhost:11434", "llama3.2");
    ollama.temperature = Some(0.2);
    let ai = AiConnectionString::new("ollama", AiModelType::Chat).with_ollama(ollama);
    let result = maintenance
        .send(PutConnectionStringOperation::new(ai.clone()))
        .await?;
    assert!(result.raft_command_index > 0);
    let stored = maintenance
        .send(GetConnectionStringsOperation::by_name(
            "ollama",
            ConnectionStringType::Ai,
        ))
        .await?;
    assert_eq!(stored.ai_connection_strings.get("ollama"), Some(&ai));

    let snowflake = SnowflakeConnectionString::new(
        "snowflake",
        "account=acc;user=etl;password=secret;db=Orders",
    );
    maintenance
        .send(PutConnectionStringOperation::new(snowflake.clone()))
        .await?;
    let stored = maintenance
        .send(GetConnectionStringsOperation::by_name(
            "snowflake",
            ConnectionStringType::Snowflake,
        ))
        .await?;
    assert_eq!(
        stored.snowflake_connection_strings.get("snowflake"),
        Some(&snowflake)
    );

    let service_bus = QueueConnectionString::azure_service_bus(
        "asb",
        AzureServiceBusConnectionSettings::with_entra_id(AzureServiceBusEntraId::new(
            "rvn-test.servicebus.windows.net",
            "tenant",
            "client",
            "secret",
        )),
    );
    let sqs = QueueConnectionString::amazon_sqs(
        "sqs",
        AmazonSqsConnectionSettings::with_basic(AmazonSqsCredentials::new(
            "access",
            "secret",
            "us-east-1",
        )),
    );
    for queue in [service_bus, sqs] {
        let name = queue.name.clone().unwrap();
        maintenance
            .send(PutConnectionStringOperation::new(queue.clone()))
            .await?;
        let stored = maintenance
            .send(GetConnectionStringsOperation::by_name(
                &name,
                ConnectionStringType::Queue,
            ))
            .await?;
        assert_eq!(stored.queue_connection_strings.get(&name), Some(&queue));
    }
    let stored = maintenance
        .send(GetConnectionStringsOperation::by_name(
            "asb",
            ConnectionStringType::Queue,
        ))
        .await?;
    let asb = &stored.queue_connection_strings["asb"];
    assert_eq!(asb.broker_type, QueueBrokerType::AzureServiceBus);
    let entra_id = asb
        .azure_service_bus_connection_settings
        .as_ref()
        .and_then(|s| s.entra_id.as_ref())
        .expect("Entra ID settings");
    assert_eq!(
        entra_id.namespace.as_deref(),
        Some("rvn-test.servicebus.windows.net")
    );

    let result = maintenance
        .send(RemoveConnectionStringOperation::new(ai))
        .await?;
    assert!(result.raft_command_index > 0);
    let after = maintenance
        .send(GetConnectionStringsOperation::by_name(
            "ollama",
            ConnectionStringType::Ai,
        ))
        .await?;
    assert!(after.ai_connection_strings.is_empty());
    Ok(())
}

fn path_based(name: &str, connection_string_name: &str) -> EmbeddingsGenerationConfiguration {
    let mut config =
        EmbeddingsGenerationConfiguration::new(name, connection_string_name, "Products");
    config.identifier = config.generate_identifier();
    config.embeddings_path_configurations = Some(vec![EmbeddingPathConfiguration::new(
        "Description",
        ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 256),
    )]);
    config.chunking_options_for_querying =
        Some(ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 256));
    config.quantization = VectorEmbeddingType::Int8;
    config
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn embeddings_generation_tasks() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_embeddings_connection_string(&store, "embeddings").await?;

    // Path-based, with chunking that splits paragraphs (overlap is allowed there).
    let mut config = path_based("Products Embeddings Path-Based", "embeddings");
    let mut description = ChunkingOptions::new(ChunkingMethod::PlainTextSplitParagraphs, 256);
    description.overlap_tokens = 32;
    let mut details = ChunkingOptions::new(ChunkingMethod::MarkDownSplitParagraphs, 512);
    details.overlap_tokens = 64;
    config.embeddings_path_configurations = Some(vec![
        EmbeddingPathConfiguration::new("Description", description),
        EmbeddingPathConfiguration::new("Details", details),
    ]);
    assert!(config.validate(true, None, true)?.is_empty());
    let Some(result) = licensed(
        store
            .maintenance()
            .send(AddEmbeddingsGenerationOperation::new(config.clone()))
            .await,
    )?
    else {
        return Ok(());
    };
    assert!(result.task_id > 0);
    assert_eq!(result.identifier, config.identifier);

    // Script-based.
    let mut script = EmbeddingsGenerationConfiguration::new(
        "Articles Embeddings Script-Based",
        "embeddings",
        "Articles",
    );
    script.identifier = script.generate_identifier();
    let mut transformation = EmbeddingsTransformation::new(
        "embeddings.generate({ text: (this.Title || '') + '\\n\\n' + (this.Body || '') });",
    );
    let mut chunking = ChunkingOptions::new(ChunkingMethod::MarkDownSplitParagraphs, 512);
    chunking.overlap_tokens = 64;
    transformation.chunking_options = chunking;
    script.embeddings_transformation = Some(transformation);
    assert!(script.validate(true, None, true)?.is_empty());
    let result = store
        .maintenance()
        .send(AddEmbeddingsGenerationOperation::new(script.clone()))
        .await?;
    assert_eq!(result.identifier, script.identifier);

    // Updating gives the task a new id.
    let mut config = path_based("Products Embeddings Update Test", "embeddings");
    let added = store
        .maintenance()
        .send(AddEmbeddingsGenerationOperation::new(config.clone()))
        .await?;
    config.quantization = VectorEmbeddingType::Single;
    config.embeddings_cache_expiration = Duration::from_secs(30 * 24 * 3600);
    let updated = store
        .maintenance()
        .send(UpdateEmbeddingsGenerationOperation::new(
            added.task_id,
            config.clone(),
        ))
        .await?;
    // A new task id (the Raft index, which tests running in parallel also move).
    assert!(updated.task_id > added.task_id);
    assert!(updated.raft_command_index > 0);

    // The ongoing task info, by name and by id, and an update from its configuration.
    let task = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::by_name(
            "Products Embeddings Update Test",
            OngoingTaskType::EmbeddingsGeneration,
        ))
        .await?;
    let Some(OngoingTask::EmbeddingsGeneration(task)) = task else {
        panic!("an embeddings generation task: {task:?}");
    };
    assert_eq!(task.task_id, updated.task_id);
    assert_eq!(
        task.task_name.as_deref(),
        Some("Products Embeddings Update Test")
    );
    assert_eq!(task.connection_string_name.as_deref(), Some("embeddings"));
    let mut configuration = task.configuration.clone().expect("the configuration");
    assert!(!configuration.store_chunk_text);
    assert_eq!(
        configuration.embeddings_cache_expiration,
        config.embeddings_cache_expiration
    );
    configuration.store_chunk_text = true;
    let reupdated = store
        .maintenance()
        .send(UpdateEmbeddingsGenerationOperation::new(
            task.task_id,
            configuration,
        ))
        .await?;
    let task = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::new(
            reupdated.task_id,
            OngoingTaskType::EmbeddingsGeneration,
        )?)
        .await?;
    let Some(OngoingTask::EmbeddingsGeneration(task)) = task else {
        panic!("an embeddings generation task: {task:?}");
    };
    let configuration = task.configuration.expect("the configuration");
    assert!(configuration.store_chunk_text);
    assert_eq!(configuration.identifier, config.identifier);
    assert_eq!(configuration.quantization, config.quantization);
    assert_eq!(
        configuration.embeddings_cache_for_querying_expiration,
        config.embeddings_cache_for_querying_expiration
    );
    let paths = configuration
        .embeddings_path_configurations
        .expect("the paths");
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].path.as_deref(), Some("Description"));
    assert_eq!(
        paths[0]
            .chunking_options
            .as_ref()
            .unwrap()
            .max_tokens_per_chunk,
        256
    );
    Ok(())
}

fn gen_ai(connection_string_name: &str) -> GenAiConfiguration {
    let mut config = GenAiConfiguration::new("GenAiTask", connection_string_name, "Users");
    config.identifier = Some("users-genai".to_owned());
    config.gen_ai_transformation = Some(GenAiTransformation::new(
        "ai.genContext({ name: this.Name });",
    ));
    config.prompt = Some("Enrich user document: {{context}}".to_owned());
    config.sample_object = Some(r#"{"result":"sample"}"#.to_owned());
    config.update_script =
        Some("function update(doc, result) { doc.genai = result; return doc; }".to_owned());
    config
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn gen_ai_tasks() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_chat_connection_string(&store, "genai").await?;

    let config = gen_ai("genai");
    assert!(config.validate(true, None, true)?.is_empty());
    let Some(added) = licensed(
        store
            .maintenance()
            .send(
                AddGenAiOperation::new(config.clone())
                    .starting_point(StartingPointChangeVector::last_document()),
            )
            .await,
    )?
    else {
        return Ok(());
    };
    assert_eq!(added.identifier, config.identifier);
    assert!(added.task_id > 0);
    assert!(added.raft_command_index > 0);

    // Update, restarting from the beginning and resetting the script.
    let mut updated_config = gen_ai("genai");
    updated_config.prompt = Some("Updated prompt: {{context}}".to_owned());
    updated_config.gen_ai_transformation = Some(GenAiTransformation::new(
        "ai.genContext({ name: this.Name, updated: true });",
    ));
    let updated = store
        .maintenance()
        .send(
            UpdateGenAiOperation::new(added.task_id, updated_config)
                .starting_point(StartingPointChangeVector::beginning_of_time())
                .reset(true),
        )
        .await?;
    // A new task id (the Raft index, which tests running in parallel also move).
    assert!(updated.task_id > added.task_id);
    assert!(updated.raft_command_index > 0);

    // Update from the ongoing task info's configuration.
    let task = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::new(
            updated.task_id,
            OngoingTaskType::GenAi,
        )?)
        .await?;
    let Some(OngoingTask::GenAi(task)) = task else {
        panic!("a GenAI task: {task:?}");
    };
    assert_eq!(task.connection_string_name.as_deref(), Some("genai"));
    let mut configuration = task.configuration.clone().expect("the configuration");
    let transformation = configuration.gen_ai_transformation.as_ref().unwrap();
    assert_eq!(transformation.validate_script(), Ok(()));
    assert!(configuration.validate(true, None, true)?.is_empty());
    configuration.prompt = Some("Prompt from the task info: {{context}}".to_owned());
    let reupdated = store
        .maintenance()
        .send(UpdateGenAiOperation::new(task.task_id, configuration))
        .await?;
    let task = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::new(
            reupdated.task_id,
            OngoingTaskType::GenAi,
        )?)
        .await?;
    let Some(OngoingTask::GenAi(task)) = task else {
        panic!("a GenAI task: {task:?}");
    };
    let configuration = task.configuration.expect("the configuration");
    assert_eq!(
        configuration.prompt.as_deref(),
        Some("Prompt from the task info: {{context}}")
    );
    assert_eq!(configuration.identifier, config.identifier);
    assert_eq!(
        configuration
            .gen_ai_transformation
            .unwrap()
            .script
            .as_deref(),
        Some("ai.genContext({ name: this.Name, updated: true });")
    );

    // Without a schema or a sample object the server refuses the task.
    let mut invalid = gen_ai("genai");
    invalid.identifier = Some("invalid-genai".to_owned());
    invalid.sample_object = None;
    let error = store
        .maintenance()
        .send(AddGenAiOperation::new(invalid))
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("You must provide either a JSON schema or a sample object"),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn ai_agents() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_chat_connection_string(&store, "ai-agents").await?;

    let mut agent = AiAgentConfiguration::new(
        "TestAgent",
        "ai-agents",
        "You are a helpful assistant for querying document data.",
    );
    agent.sample_object = Some(
        r#"{"result":"sample result data","queryTime":"time taken to process query"}"#.to_owned(),
    );
    agent.parameters = vec![AiAgentParameter::with_description(
        "query",
        "The query to execute against the database",
    )];
    agent.max_model_iterations_per_call = Some(3);
    let mut query = AiAgentToolQuery::new(
        "execute-query",
        "Executes the provided query against the database",
        "from @collection as c where c.name == $queryName select c",
    );
    query.parameters_sample_object = Some(r#"{"queryName":"Example query parameter"}"#.to_owned());
    agent.queries = vec![query];

    let Some(created) = licensed(store.ai().create_agent(agent.clone()).await)? else {
        return Ok(());
    };
    let identifier = created.identifier.clone().expect("an identifier");
    assert!(!identifier.is_empty());
    assert!(created.raft_command_index > 0);
    let stored = store.ai().agent(&identifier).await?.expect("the agent");
    assert_eq!(stored.name, agent.name);
    assert_eq!(stored.connection_string_name, agent.connection_string_name);
    assert_eq!(stored.system_prompt, agent.system_prompt);

    // Updating the same agent.
    let mut updated = agent.clone();
    updated.identifier = Some(identifier.clone());
    updated.system_prompt = Some("updated prompt".to_owned());
    updated.parameters = vec![AiAgentParameter::with_description("p", "param")];
    store
        .maintenance()
        .send(AddOrUpdateAiAgentOperation::new(updated))
        .await?;
    let stored = store.ai().agent(&identifier).await?.expect("the agent");
    assert_eq!(stored.system_prompt.as_deref(), Some("updated prompt"));
    assert_eq!(stored.parameters.len(), 1);
    assert_eq!(stored.parameters[0].name.as_deref(), Some("p"));

    // A typed sample object.
    #[derive(serde::Serialize)]
    struct Answer {
        text: String,
    }
    let typed = store
        .ai()
        .create_agent_with_sample(
            AiAgentConfiguration::new("Typed", "ai-agents", "Answer."),
            &Answer {
                text: "text".to_owned(),
            },
        )
        .await?;
    let typed_agent = store
        .ai()
        .agent(typed.identifier.as_deref().unwrap())
        .await?
        .expect("the typed agent");
    assert_eq!(
        typed_agent.sample_object.as_deref(),
        Some(r#"{"text":"text"}"#)
    );

    // Listing and deleting.
    let agents = store.ai().agents().await?;
    assert_eq!(agents.ai_agents.len(), 2);
    assert!(
        agents
            .ai_agents
            .iter()
            .any(|a| a.name.as_deref() == Some("TestAgent"))
    );
    for identifier in [identifier.as_str(), typed.identifier.as_deref().unwrap()] {
        let deleted = store.ai().delete_agent(identifier).await?;
        assert!(deleted.raft_command_index > 0);
    }
    assert!(store.ai().agents().await?.ai_agents.is_empty());
    // The server answers an error for a missing agent (C#'s GetAgent throws).
    let error = store.ai().agent(&identifier).await.unwrap_err();
    assert!(error.to_string().contains("doesn't exists"), "{error}");

    // Without a schema or a sample object the client refuses the agent.
    let error = store
        .ai()
        .create_agent(AiAgentConfiguration::new("BadAgent", "ai-agents", "prompt"))
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Please provide a non-empty value for either"),
        "{error}"
    );
    Ok(())
}
