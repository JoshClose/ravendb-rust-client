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
    AiAgentConfiguration, AiAgentParameter, AiAgentToolAction, AiAgentToolQuery,
};

/// The answers the support agent gives.
#[derive(serde::Serialize, serde::Deserialize)]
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
    // An action: the model asks, and the client does it (see "Handling actions").
    let mut cancel = AiAgentToolAction::new("CancelOrder", "Cancels one of the customer's orders");
    cancel.parameters_sample_object = Some(r#"{ "OrderId": "orders/1-A" }"#.into());
    agent.actions = vec![cancel];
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

// ANCHOR: conversation
use ravendb_client::documents::ai::{AiConversationCreationOptions, AiConversationResult};

/// Asks the support agent about a customer's orders in a new conversation, then asks a
/// follow-up in the same conversation. Returns the conversation's id.
pub async fn ask_support(store: &DocumentStore, agent_id: &str) -> Result<String> {
    // The agent's `customer` parameter, for this conversation.
    let options =
        AiConversationCreationOptions::new().add_parameter("customer", "companies/1-A")?;
    // An id ending with `/` starts a new conversation; the server names it.
    let mut chat = store
        .ai()
        .conversation(agent_id, "chats/", Some(options), None)?;
    chat.set_user_prompt("When did my last order ship?")?;
    let reply = chat.run::<SupportAnswer>().await?;
    assert_eq!(reply.status, AiConversationResult::Done);
    println!("{}", reply.answer.expect("the agent's answer").answer);
    if let Some(usage) = reply.usage {
        println!("{} tokens in {:?}", usage.total_tokens, reply.elapsed);
    }

    // The conversation is a document: open it again by id, here or anywhere, to go on.
    let id = chat.id()?.to_owned();
    let mut chat = store.ai().conversation(agent_id, &id, None, None)?;
    chat.set_user_prompt("And the one before?")?;
    let reply = chat.run::<SupportAnswer>().await?;
    println!("{}", reply.answer.expect("the agent's answer").answer);
    Ok(id)
}
// ANCHOR_END: conversation

// ANCHOR: handle
use ravendb_client::documents::operations::{PatchOperation, PatchRequest, PatchStatus};

/// The arguments of the agent's `CancelOrder` action.
#[derive(serde::Deserialize)]
pub struct CancelOrder {
    #[serde(rename = "OrderId")]
    pub order_id: String,
}

/// Lets the agent cancel orders: when the model asks for `CancelOrder`, the handler runs and
/// what it returns goes back to the model, all within `run`.
pub async fn cancel_with_a_handler(store: &DocumentStore, agent_id: &str) -> Result<String> {
    let options =
        AiConversationCreationOptions::new().add_parameter("customer", "companies/1-A")?;
    let mut chat = store
        .ai()
        .conversation(agent_id, "chats/", Some(options), None)?;
    let orders = store.clone();
    chat.handle("CancelOrder", move |args: CancelOrder| {
        let store = orders.clone();
        async move {
            let patch = PatchRequest::new("this.Status = 'Canceled';");
            let status = store
                .operations()
                .send_patch(PatchOperation::new(&args.order_id, patch)?)
                .await?;
            // A string goes to the model as it is; other values as JSON.
            Ok::<_, ravendb_client::Error>(match status {
                PatchStatus::Patched => "The order is canceled.",
                _ => "There is no such order.",
            })
        }
    })?;
    chat.set_user_prompt("Please cancel orders/1-A.")?;
    let reply = chat.run::<SupportAnswer>().await?;
    Ok(reply.answer.expect("the agent's answer").answer)
}
// ANCHOR_END: handle

// ANCHOR: receive
use ravendb_client::documents::operations::ai::agents::AiAgentActionRequest;

/// Cancels orders only with a person's approval: the run stops with the action pending, and
/// the response goes with the next run.
pub async fn cancel_after_approval(store: &DocumentStore, agent_id: &str) -> Result<String> {
    let options =
        AiConversationCreationOptions::new().add_parameter("customer", "companies/1-A")?;
    let mut chat = store
        .ai()
        .conversation(agent_id, "chats/", Some(options), None)?;
    // A receiver doesn't answer; this one only logs the request.
    chat.receive(
        "CancelOrder",
        |request: AiAgentActionRequest, args: CancelOrder| {
            println!("{} asks to cancel {}", request.tool_id, args.order_id);
            std::future::ready(Ok::<_, std::convert::Infallible>(()))
        },
    )?;
    chat.set_user_prompt("Please cancel orders/1-A.")?;
    let mut reply = chat.run::<SupportAnswer>().await?;
    while reply.status == AiConversationResult::ActionRequired {
        for action in chat.required_actions()?.to_vec() {
            // Ask someone, then answer the model.
            chat.add_action_response(&action.tool_id, "A manager declined the cancellation.")?;
        }
        reply = chat.run::<SupportAnswer>().await?;
    }
    Ok(reply.answer.expect("the agent's answer").answer)
}
// ANCHOR_END: receive

// ANCHOR: streaming
/// Prints the agent's answer as the model writes it.
pub async fn stream_the_answer(store: &DocumentStore, agent_id: &str) -> Result<String> {
    let options =
        AiConversationCreationOptions::new().add_parameter("customer", "companies/1-A")?;
    let mut chat = store
        .ai()
        .conversation(agent_id, "chats/", Some(options), None)?;
    chat.set_user_prompt("Summarize my recent orders.")?;
    // `answer` is the property of `SupportAnswer` to stream.
    let reply = chat
        .stream::<SupportAnswer, _, _, _>("answer", |chunk: String| async move {
            print!("{chunk}");
            Ok::<_, std::io::Error>(())
        })
        .await?;
    println!();
    // The whole answer is there too.
    Ok(reply.answer.expect("the agent's answer").answer)
}
// ANCHOR_END: streaming

// ANCHOR: messages
use ravendb_client::documents::operations::ai::agents::{
    AiConversationDetailLevel, GetConversationMessagesOptions,
};

/// Prints a conversation: the questions and answers, then the tool calls of its last ten
/// messages.
pub async fn print_conversation(store: &DocumentStore, conversation_id: &str) -> Result<usize> {
    let Some(conversation) = store.ai().conversation_messages(conversation_id).await? else {
        return Ok(0);
    };
    for message in &conversation.messages {
        let text = message.content.as_deref().unwrap_or_default();
        println!("{}: {text}", message.role);
    }

    let options = GetConversationMessagesOptions::new(conversation_id)
        .page_size(10)
        .detail_level(AiConversationDetailLevel::Detailed);
    if let Some(page) = store
        .ai()
        .conversation_messages_with_options(options)
        .await?
    {
        for call in page.messages.iter().flat_map(|m| &m.tool_calls) {
            println!("{}({}) -> {:?}", call.name, call.arguments, call.result);
        }
    }
    Ok(conversation.messages.len())
}
// ANCHOR_END: messages

/// The fake OpenAI-compatible model of ravendb-client's integration tests, which the
/// conversation samples talk to instead of a real model. Declared here rather than in `mod
/// tests`, so the path starts at `src/`: from inside `mod tests` it would start at
/// `src/ai/tests/`, which doesn't exist, and Linux won't resolve `..` through a missing
/// directory.
#[cfg(all(test, feature = "licensed-tests"))]
#[path = "../../../crates/ravendb-client/tests/support/fake_model.rs"]
mod fake_model;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        add_ai_connection_strings(&store, "sk-test").await?;
        assert_eq!(
            embed_product_descriptions(&store).await?.as_deref(),
            Some("product-descriptions")
        );
        // Needs a license: an unlicensed server refuses GenAI tasks.
        #[cfg(feature = "licensed-tests")]
        {
            assert!(flag_spam(&store).await? > 0);
            let agent = create_support_agent(&store).await?;
            assert_eq!(store.ai().agents().await?.ai_agents.len(), 1);
            store.ai().delete_agent(&agent).await?;
        }
        store.close().await;
        db.delete().await?;
        Ok(())
    }

    /// Runs the conversation samples with the `chat` connection string pointed at the fake
    /// model, which answers from a script. Agents need a license.
    #[cfg(feature = "licensed-tests")]
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_conversation_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        use super::fake_model::{FakeModel, Reply};
        use serde_json::json;

        let db = ravendb_test_driver::database().await?;
        let store = &db.store()?;
        let model = FakeModel::start().await?;
        model.put_connection_string(store, "chat").await?;
        let agent = &create_support_agent(store).await?;
        let answer = |text: &str| Reply::json(&json!({ "answer": text, "order_ids": [] }));

        // The model runs the agent's query (the server answers it), then answers twice.
        model.reply(Reply::tool_call("call_1", "recent-orders", &json!({})));
        model.reply(answer("It shipped on Monday."));
        model.reply(answer("The week before."));
        let id = ask_support(store, agent).await?;
        assert!(id.starts_with("chats/"), "{id}");

        let mut command = ravendb_client::documents::commands::PutDocumentCommand::new(
            "orders/1-A",
            None,
            &json!({ "Status": "Open", "@metadata": { "@collection": "Orders" } }),
        )?;
        store
            .request_executor(None)?
            .execute(&mut command, None)
            .await?;
        model.reply(Reply::tool_call(
            "call_2",
            "CancelOrder",
            &json!({ "OrderId": "orders/1-A" }),
        ));
        model.reply(answer("Done: orders/1-A is canceled."));
        assert_eq!(
            cancel_with_a_handler(store, agent).await?,
            "Done: orders/1-A is canceled."
        );
        let requests = model.chat_requests();
        let messages = requests.last().expect("a request")["messages"].to_string();
        assert!(messages.contains("The order is canceled."), "{messages}");

        model.reply(Reply::tool_call(
            "call_3",
            "CancelOrder",
            &json!({ "OrderId": "orders/1-A" }),
        ));
        model.reply(answer("A manager declined it."));
        assert_eq!(
            cancel_after_approval(store, agent).await?,
            "A manager declined it."
        );

        model.reply(answer("Two orders, both shipped."));
        assert_eq!(
            stream_the_answer(store, agent).await?,
            "Two orders, both shipped."
        );

        // The first conversation: the parameters (a user message the server adds for the
        // model), two questions and two answers.
        assert_eq!(print_conversation(store, &id).await?, 5);
        assert_eq!(model.remaining_replies(), 0);
        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
