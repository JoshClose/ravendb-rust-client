//! Samples for the "AI integrations" page (`book/src/ai.md`, RavenDB 7.2).

// ANCHOR: connection_strings
use ravendb_client::documents::operations::ai::{
    AiConnectionString, AiModelType, EmbeddedSettings, OpenAiSettings,
};
use ravendb_client::documents::operations::connection_strings::{
    ConnectionString, PutConnectionStringOperation,
};
use ravendb_client::prelude::*;

/// Adds two AI connection strings: the server's embedded model for embeddings, and an
/// OpenAI-compatible chat model.
pub async fn add_ai_connection_strings(store: &DocumentStore, api_key: &str) -> Result<()> {
    let embeddings = AiConnectionString::new("local-embeddings", AiModelType::TextEmbeddings)
        .with_embedded(EmbeddedSettings::new());
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(embeddings))
        .await?;

    let mut chat = AiConnectionString::new("chat", AiModelType::Chat).with_open_ai(
        OpenAiSettings::new(api_key, "https://api.openai.com/v1", "gpt-4o-mini"),
    );
    // The client checks a connection string the way the server will.
    let mut errors = Vec::new();
    chat.validate(&mut errors)?;
    assert!(errors.is_empty(), "{errors:?}");
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(chat))
        .await?;
    Ok(())
}
// ANCHOR_END: connection_strings

// ANCHOR: embeddings
use ravendb_client::documents::operations::ai::{
    AddEmbeddingsGenerationOperation, ChunkingMethod, ChunkingOptions, EmbeddingPathConfiguration,
    EmbeddingsGenerationConfiguration,
};

/// Keeps embeddings of every product's description, split into chunks of up to 256 tokens.
/// Returns the task's identifier, which vector searches name.
pub async fn embed_product_descriptions(store: &DocumentStore) -> Result<Option<String>> {
    let configuration = EmbeddingsGenerationConfiguration::new(
        "product-descriptions",
        "local-embeddings",
        "Products",
    )
    .with_path(EmbeddingPathConfiguration::new(
        "Description",
        ChunkingOptions::new(ChunkingMethod::PlainTextSplitParagraphs, 256),
    ));
    let result = store
        .maintenance()
        .send(AddEmbeddingsGenerationOperation::new(configuration))
        .await?;
    Ok(result.identifier)
}
// ANCHOR_END: embeddings

// ANCHOR: gen_ai
use ravendb_client::documents::StartingPointChangeVector;
use ravendb_client::documents::operations::ai::{
    AddGenAiOperation, GenAiConfiguration, GenAiTransformation,
};

/// Asks the chat model whether each new comment is spam, and stores the answer on the
/// comment. Comments that exist already are left alone.
pub async fn flag_spam(store: &DocumentStore) -> Result<i64> {
    let mut configuration = GenAiConfiguration::new("spam-filter", "chat", "Comments");
    // What the model sees for each document.
    configuration.gen_ai_transformation = Some(GenAiTransformation::new(
        "ai.genContext({ Text: this.Text });",
    ));
    configuration.prompt = Some("Is this comment spam?".into());
    // The shape of the answer.
    configuration.sample_object = Some(r#"{ "Spam": true }"#.into());
    // What to do with the answer ($output).
    configuration.update_script = Some("this.Spam = $output.Spam;".into());
    let result = store
        .maintenance()
        .send(
            AddGenAiOperation::new(configuration)
                .starting_point(StartingPointChangeVector::last_document()),
        )
        .await?;
    Ok(result.task_id)
}
// ANCHOR_END: gen_ai

// ANCHOR: agents
use ravendb_client::documents::operations::ai::agents::{
    AiAgentConfiguration, AiAgentParameter, AiAgentToolQuery,
};

/// The answers the support agent gives.
#[derive(serde::Serialize)]
pub struct SupportAnswer {
    pub answer: String,
    pub order_ids: Vec<String>,
}

/// Creates an agent that answers questions about a customer's orders, and returns its
/// identifier.
pub async fn create_support_agent(store: &DocumentStore) -> Result<String> {
    let mut agent = AiAgentConfiguration::new(
        "Support",
        "chat",
        "You answer questions about the customer's orders.",
    );
    // Each conversation passes the customer; the model never sees or invents it.
    agent.parameters = vec![AiAgentParameter::with_description(
        "customer",
        "The customer's document id",
    )];
    let mut recent_orders = AiAgentToolQuery::new(
        "recent-orders",
        "The customer's ten most recent orders",
        "from Orders where Company = $customer order by OrderedAt desc limit 10",
    );
    // The model passes no values of its own to this query.
    recent_orders.parameters_sample_object = Some("{}".into());
    agent.queries = vec![recent_orders];
    let sample = SupportAnswer {
        answer: "Your order shipped on Monday.".into(),
        order_ids: vec!["orders/1-A".into()],
    };
    let created = store.ai().create_agent_with_sample(agent, &sample).await?;
    let identifier = created.identifier.expect("the server names the agent");

    let stored = store.ai().agent(&identifier).await?.expect("the agent");
    assert_eq!(stored.queries.len(), 1);
    Ok(identifier)
}
// ANCHOR_END: agents

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        add_ai_connection_strings(&store, "sk-test").await?;
        match embed_product_descriptions(&store).await {
            // AI integrations need a license.
            Err(Error::LicenseLimit { .. }) => {}
            result => {
                assert_eq!(result?.as_deref(), Some("product-descriptions"));
                assert!(flag_spam(&store).await? > 0);
                let agent = create_support_agent(&store).await?;
                assert_eq!(store.ai().agents().await?.ai_agents.len(), 1);
                store.ai().delete_agent(&agent).await?;
            }
        }
        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
