//! The conversation API end to end (7.2): `store.ai().conversation(…)` (`AiConversation`)
//! against a live server that calls a fake model instead of a real provider.
//!
//! The model is `support/fake_model.rs` (an OpenAI-compatible chat completions server in this
//! process, reached by the server at `host.docker.internal`); only that file of the support
//! module is used. Written from the behavior of the C# client's `AiConversation` at 7.2.11;
//! the reference clients' conversation tests that need a server use a real model, so none is
//! ported here (their logic tests are the unit tests in `src/documents/ai/conversation`).
//!
//! AI agents need a licensed server (`LicenseLimitException` otherwise), so every test is
//! behind the test-only `licensed-tests` feature. The blocking test also needs `blocking`.

#![cfg(feature = "licensed-tests")]

#[path = "support/fake_model.rs"]
mod fake_model;

use fake_model::{FakeModel, Reply};
use ravendb_client::documents::ai::{
    AiConversationResult, AiHandleErrorStrategy, AiOutputOptions, UnhandledActionEventArgs,
};
use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::documents::operations::ai::agents::{
    AiAgentActionRequest, AiAgentConfiguration, AiAgentToolAction, AiConversationDetailLevel,
    AiMessageRole, GetConversationMessagesOptions,
};
use ravendb_client::documents::operations::attachments::PutAttachmentOperation;
use ravendb_client::prelude::*;
use ravendb_test_driver::TestDatabase;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;
type BoxResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const CONNECTION_STRING: &str = "fake-model";
const SYSTEM_PROMPT: &str = "You answer questions about the weather.";

/// The agent's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Answer {
    #[serde(rename = "Answer")]
    answer: String,
}

/// The arguments of `GetTemperature`.
#[derive(Debug, Deserialize)]
struct CityArgs {
    #[serde(rename = "City")]
    city: String,
}

/// A fake model, a fresh database with a chat connection string to the model, and the weather
/// agent.
struct Setup {
    model: FakeModel,
    store: DocumentStore,
    agent_id: String,
    /// Dropping it deletes the database.
    _db: TestDatabase,
}

async fn setup() -> BoxResult<Setup> {
    let model = FakeModel::start().await?;
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    model
        .put_connection_string(&store, CONNECTION_STRING)
        .await?;
    let created = store.ai().create_agent(weather_agent()).await?;
    Ok(Setup {
        model,
        store,
        agent_id: created.identifier.expect("an agent identifier"),
        _db: db,
    })
}

/// An agent that answers `{"Answer": …}`, with the actions `GetTemperature` (a city) and
/// `NotifyUser` and `GetTime` (no arguments).
fn weather_agent() -> AiAgentConfiguration {
    let mut agent = AiAgentConfiguration::new("Weather", CONNECTION_STRING, SYSTEM_PROMPT);
    agent.sample_object = Some(r#"{"Answer":"the answer"}"#.to_owned());
    let mut temperature =
        AiAgentToolAction::new("GetTemperature", "Gets the temperature in a city");
    temperature.parameters_sample_object = Some(r#"{"City":"the city name"}"#.to_owned());
    let mut notify = AiAgentToolAction::new("NotifyUser", "Asks the user to confirm");
    notify.parameters_sample_object = Some(r#"{"Message":"the message"}"#.to_owned());
    // The server needs a schema or a sample for every action: `{}` for no arguments.
    let mut time = AiAgentToolAction::new("GetTime", "Gets the current time");
    time.parameters_sample_object = Some("{}".to_owned());
    agent.actions = vec![temperature, notify, time];
    agent
}

/// The `tool` message the model got for `tool_call_id` in its `call`-th request.
fn tool_message(model: &FakeModel, call: usize, tool_call_id: &str) -> Value {
    let requests = model.chat_requests();
    requests[call]["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|m| m["role"] == "tool" && m["tool_call_id"] == tool_call_id)
        .cloned()
        .unwrap_or_else(|| panic!("no tool message for {tool_call_id} in {}", requests[call]))
}

/// A new conversation: an answer, then a second turn of the same conversation, then the same
/// conversation opened again by id.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn run_starts_and_continues_a_conversation() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::json(&json!({ "Answer": "Sunny, 21 degrees." })));
    model.reply(Reply::json(&json!({ "Answer": "Rain tomorrow." })));
    model.reply(Reply::json(&json!({ "Answer": "Yes, take one." })));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    assert!(chat.id().is_err());
    chat.set_user_prompt("What is the weather in Paris?")?;
    let first = chat.run::<Answer>().await?;
    assert_eq!(first.status, AiConversationResult::Done);
    assert_eq!(first.answer.unwrap().answer, "Sunny, 21 degrees.");
    assert!(first.usage.is_some());
    let id = chat.id()?.to_owned();
    assert!(id.starts_with("chats/"), "{id}");
    let first_change_vector = chat.change_vector().expect("a change vector").to_owned();

    chat.set_user_prompt("And tomorrow?")?;
    let second = chat.run::<Answer>().await?;
    assert_eq!(second.answer.unwrap().answer, "Rain tomorrow.");
    assert_eq!(chat.id()?, id);
    assert_ne!(chat.change_vector(), Some(first_change_vector.as_str()));

    // Nothing new to say: no request.
    let nothing = chat.run::<Answer>().await?;
    assert_eq!(nothing.status, AiConversationResult::Done);
    assert_eq!(nothing.answer, None);
    assert_eq!(model.chat_requests().len(), 2);

    // The same conversation, opened again: the model gets the whole history.
    let mut again = store.ai().conversation(&agent_id, &id, None, None)?;
    again.set_user_prompt("Do I need an umbrella?")?;
    let third = again.run::<Answer>().await?;
    assert_eq!(third.answer.unwrap().answer, "Yes, take one.");
    let requests = model.chat_requests();
    let messages = requests[2]["messages"].as_array().expect("messages");
    // System, then three questions and two answers.
    assert_eq!(messages.len(), 6, "{messages:?}");
    assert_eq!(messages[0]["content"], SYSTEM_PROMPT);
    assert_eq!(model.remaining_replies(), 0);
    Ok(())
}

/// A stale change vector fails the turn with a concurrency error; the conversation takes the
/// actual change vector, so the next turn goes through.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_concurrency_error_updates_the_change_vector() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::json(&json!({ "Answer": "Fine." })));
    model.reply(Reply::json(&json!({ "Answer": "Still fine." })));
    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.set_user_prompt("Hello.")?;
    chat.run::<Answer>().await?;
    let id = chat.id()?.to_owned();
    let actual = chat.change_vector().expect("a change vector").to_owned();

    let mut stale =
        store
            .ai()
            .conversation(&agent_id, &id, None, Some("A:1-AAAAAAAAAAAAAAAAAAAAAA"))?;
    stale.set_user_prompt("Again.")?;
    let error = stale.run::<Answer>().await.unwrap_err();
    assert!(error.is_concurrency(), "{error:?}");
    assert_eq!(stale.change_vector(), Some(actual.as_str()));
    assert_eq!(model.chat_requests().len(), 1);

    stale.set_user_prompt("Again, please.")?;
    let answer = stale.run::<Answer>().await?;
    assert_eq!(answer.answer.unwrap().answer, "Still fine.");
    Ok(())
}

/// Output options for one turn: a sample object, a JSON schema, and plain text.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn run_with_schema_sets_the_answers_shape_for_a_turn() -> TestResult {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Forecast {
        #[serde(rename = "Summary")]
        summary: String,
        #[serde(rename = "High")]
        high: i32,
    }
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::json(&json!({ "Summary": "Warm", "High": 25 })));
    model.reply(Reply::json(&json!({ "City": "Paris" })));
    model.reply(Reply::content("Sunny all day."));
    model.reply(Reply::content("Clouds later."));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.set_user_prompt("Forecast?")?;
    let sample = Forecast {
        summary: "a short summary".to_owned(),
        high: 20,
    };
    let forecast = chat.run_with_sample(&sample).await?;
    assert_eq!(
        forecast.answer,
        Some(Forecast {
            summary: "Warm".to_owned(),
            high: 25
        })
    );

    chat.set_user_prompt("Which city?")?;
    // The server passes the schema on as the model's `json_schema`: OpenAI's form, with a name.
    let schema = r#"{"name":"city","strict":true,"schema":{"type":"object","properties":{"City":{"type":"string"}},"required":["City"],"additionalProperties":false}}"#;
    let city = chat.run_with_output_schema::<Value>(schema).await?;
    assert_eq!(city.answer, Some(json!({ "City": "Paris" })));

    chat.set_user_prompt("In plain words?")?;
    let text = chat.run::<String>().await?;
    assert_eq!(text.answer.as_deref(), Some("Sunny all day."));

    chat.set_user_prompt("Anything else?")?;
    let text = chat
        .run_with_schema::<String>(AiOutputOptions::no_schema())
        .await?;
    assert_eq!(text.answer.as_deref(), Some("Clouds later."));

    let requests = model.chat_requests();
    let schema_of =
        |call: usize| requests[call]["response_format"]["json_schema"]["schema"].clone();
    assert_eq!(
        schema_of(0)["properties"],
        json!({
            "Summary": { "type": "string", "description": "a short summary" },
            "High": { "type": "integer" }
        })
    );
    assert_eq!(schema_of(1)["required"], json!(["City"]));
    assert_eq!(
        requests[1]["response_format"]["json_schema"]["name"],
        "city"
    );
    assert_eq!(requests[2].get("response_format"), None);
    assert_eq!(requests[3].get("response_format"), None);
    Ok(())
}

/// Handlers answer the model's actions within one run: a typed handler, a handler without
/// arguments, a receiver that answers with a responder, and the unhandled-action event.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn handlers_answer_the_models_actions_within_a_run() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::tool_call(
        "call_1",
        "GetTemperature",
        &json!({ "City": "Paris" }),
    ));
    model.reply(Reply::tool_call("call_2", "GetTime", &json!({})));
    model.reply(Reply::tool_call(
        "call_3",
        "NotifyUser",
        &json!({ "Message": "Bring a coat?" }),
    ));
    model.reply(Reply::json(
        &json!({ "Answer": "21 degrees at noon; bring a coat." }),
    ));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    let cities = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&cities);
    chat.handle("GetTemperature", move |args: CityArgs| {
        seen.lock().unwrap().push(args.city.clone());
        async move { Ok::<_, Infallible>(json!({ "City": args.city, "Celsius": 21 })) }
    })?;
    chat.handle_without_arguments("GetTime", || {
        std::future::ready(Ok::<_, Infallible>("12:00"))
    })?;
    let responder = chat.responder();
    chat.receive(
        "NotifyUser",
        move |request: AiAgentActionRequest, args: Value| {
            assert_eq!(args["Message"], "Bring a coat?");
            std::future::ready(
                responder.add_action_response(&request.tool_id, "The user said yes."),
            )
        },
    )?;
    chat.set_user_prompt("How warm is it in Paris, and what should I wear?")?;
    let answer = chat.run::<Answer>().await?;

    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(
        answer.answer.unwrap().answer,
        "21 degrees at noon; bring a coat."
    );
    assert_eq!(*cities.lock().unwrap(), vec!["Paris".to_owned()]);
    assert_eq!(chat.required_actions()?, &[]);
    assert_eq!(model.chat_requests().len(), 4);
    assert_eq!(model.remaining_replies(), 0);
    assert_eq!(
        serde_json::from_str::<Value>(
            tool_message(&model, 1, "call_1")["content"]
                .as_str()
                .unwrap()
        )?,
        json!({ "City": "Paris", "Celsius": 21 })
    );
    assert_eq!(tool_message(&model, 2, "call_2")["content"], "12:00");
    assert_eq!(
        tool_message(&model, 3, "call_3")["content"],
        "The user said yes."
    );

    // An action without a handler goes to the unhandled-action event.
    model.reply(Reply::tool_call(
        "call_4",
        "NotifyUser",
        &json!({ "Message": "x" }),
    ));
    model.reply(Reply::json(&json!({ "Answer": "Done." })));
    let mut other = store.ai().conversation(&agent_id, "chats/", None, None)?;
    other.on_unhandled_action(|args: UnhandledActionEventArgs| {
        let added = args.responder.add_action_response(
            &args.action.tool_id,
            format!("no handler for {}", args.action.name),
        );
        std::future::ready(added)
    });
    other.set_user_prompt("Notify me.")?;
    let answer = other.run::<Answer>().await?;
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(
        tool_message(&model, 5, "call_4")["content"],
        "no handler for NotifyUser"
    );

    // Without the event, the run fails.
    model.reply(Reply::tool_call(
        "call_5",
        "NotifyUser",
        &json!({ "Message": "x" }),
    ));
    let mut unhandled = store.ai().conversation(&agent_id, "chats/", None, None)?;
    unhandled.set_user_prompt("Notify me again.")?;
    let error = unhandled.run::<Answer>().await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("There is no action defined for action 'NotifyUser'"),
        "{error}"
    );
    Ok(())
}

/// A receiver that doesn't answer: the run ends with the action pending, the response is
/// added by hand, and the next run finishes the conversation.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn actions_can_be_answered_after_the_run() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::tool_call(
        "call_notify",
        "NotifyUser",
        &json!({ "Message": "Cancel the picnic?" }),
    ));
    model.reply(Reply::json(&json!({ "Answer": "The picnic is canceled." })));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.receive("NotifyUser", |_, _: Value| {
        std::future::ready(Ok::<_, Infallible>(()))
    })?;
    chat.set_user_prompt("Should we cancel the picnic?")?;
    let pending = chat.run::<Answer>().await?;
    assert_eq!(pending.status, AiConversationResult::ActionRequired);
    assert_eq!(pending.answer, None);
    let required = chat.required_actions()?.to_vec();
    assert_eq!(required.len(), 1);
    assert_eq!(required[0].name, "NotifyUser");
    assert_eq!(required[0].tool_id, "call_notify");
    assert_eq!(
        serde_json::from_str::<Value>(&required[0].arguments)?,
        json!({ "Message": "Cancel the picnic?" })
    );

    chat.add_action_response_json(&required[0].tool_id, &json!({ "Confirmed": true }))?;
    let done = chat.run::<Answer>().await?;
    assert_eq!(done.status, AiConversationResult::Done);
    assert_eq!(done.answer.unwrap().answer, "The picnic is canceled.");
    assert_eq!(
        tool_message(&model, 1, "call_notify")["content"],
        r#"{"Confirmed":true}"#
    );

    // The same conversation opened elsewhere sees the pending action in its first turn.
    model.reply(Reply::tool_call(
        "call_again",
        "NotifyUser",
        &json!({ "Message": "Reschedule?" }),
    ));
    chat.set_user_prompt("Ask me about rescheduling.")?;
    chat.run::<Answer>().await?;
    let mut elsewhere = store.ai().conversation(&agent_id, chat.id()?, None, None)?;
    elsewhere.receive("NotifyUser", |_, _: Value| {
        std::future::ready(Ok::<_, Infallible>(()))
    })?;
    let pending = elsewhere.run::<Answer>().await?;
    assert_eq!(pending.status, AiConversationResult::ActionRequired);
    assert_eq!(elsewhere.required_actions()?[0].tool_id, "call_again");
    Ok(())
}

/// Streaming: the answer's property arrives in chunks, also across a turn that runs a
/// handler, and a plain-text answer streams whole.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stream_sends_the_answer_in_chunks() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    let text = "The weather in Paris is sunny and warm.";
    model.reply(Reply::tool_call(
        "call_1",
        "GetTemperature",
        &json!({ "City": "Paris" }),
    ));
    model.reply(Reply::json(&json!({ "Answer": text })));
    model.reply(Reply::content("Clear skies tonight."));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.handle("GetTemperature", |_: CityArgs| async {
        Ok::<_, Infallible>("24 degrees")
    })?;
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&chunks);
    chat.set_user_prompt("What is the weather in Paris?")?;
    let answer = chat
        .stream::<Answer, _, _, _>("Answer", move |chunk: String| {
            seen.lock().unwrap().push(chunk);
            std::future::ready(Ok::<_, Infallible>(()))
        })
        .await?;
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer.unwrap().answer, text);
    let streamed = chunks.lock().unwrap().clone();
    assert!(streamed.len() > 1, "{streamed:?}");
    assert_eq!(streamed.concat(), text);
    let requests = model.chat_requests();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|r| r["stream"] == true));
    assert_eq!(tool_message(&model, 1, "call_1")["content"], "24 degrees");

    let whole = Arc::new(Mutex::new(String::new()));
    let seen = Arc::clone(&whole);
    chat.set_user_prompt("And tonight, in plain words?")?;
    let answer = chat
        .stream::<String, _, _, _>("", move |chunk: String| {
            seen.lock().unwrap().push_str(&chunk);
            std::future::ready(Ok::<_, Infallible>(()))
        })
        .await?;
    assert_eq!(answer.answer.as_deref(), Some("Clear skies tonight."));
    assert_eq!(*whole.lock().unwrap(), "Clear skies tonight.");
    assert_eq!(model.chat_requests()[2].get("response_format"), None);
    Ok(())
}

/// An artificial action: a tool call and its response added to the conversation as if the
/// model had made the call.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn artificial_actions_reach_the_model() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::json(&json!({ "Answer": "A jacket will do." })));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.add_artificial_action_with_response_json(
        "GetTemperature",
        &json!({ "City": "Paris", "Celsius": 12 }),
    )?;
    chat.set_user_prompt("What should I wear?")?;
    let answer = chat.run::<Answer>().await?;
    assert_eq!(answer.answer.unwrap().answer, "A jacket will do.");

    let requests = model.chat_requests();
    let messages = requests[0]["messages"].as_array().expect("messages");
    let call = messages
        .iter()
        .find(|m| m["role"] == "assistant" && m["tool_calls"].is_array())
        .unwrap_or_else(|| panic!("an artificial tool call in {messages:?}"));
    assert_eq!(call["tool_calls"][0]["function"]["name"], "GetTemperature");
    let tool_call_id = call["tool_calls"][0]["id"].as_str().expect("an id");
    let response = tool_message(&model, 0, tool_call_id);
    assert_eq!(
        serde_json::from_str::<Value>(response["content"].as_str().unwrap())?,
        json!({ "City": "Paris", "Celsius": 12 })
    );
    Ok(())
}

/// Attachments: one sent with the turn and one copied from a document reach the model and are
/// stored on the conversation.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn attachments_reach_the_model() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    let mut command = PutDocumentCommand::new(
        "trips/1",
        None,
        &json!({ "Name": "Lyon", "@metadata": { "@collection": "Trips" } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    store
        .operations()
        .send(
            PutAttachmentOperation::new("trips/1", "itinerary.txt", b"Lyon on Friday.".to_vec())
                .content_type("text/plain"),
        )
        .await?;
    model.reply(Reply::json(
        &json!({ "Answer": "Take an umbrella to Lyon." }),
    ));

    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.add_attachment(
        "notes.txt",
        b"Rain is expected at noon.".to_vec(),
        "text/plain",
    )?;
    chat.copy_attachment_from("trips/1", "itinerary.txt")?;
    chat.set_user_prompt("Read my notes and my itinerary.")?;
    let answer = chat.run::<Answer>().await?;
    assert_eq!(answer.answer.unwrap().answer, "Take an umbrella to Lyon.");

    // Both go with the prompt; the server sends the copied one base64-encoded.
    let requests = model.chat_requests();
    let messages = requests[0]["messages"].as_array().expect("messages");
    assert_eq!(
        messages.last(),
        Some(&json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "Rain is expected at noon." },
                { "type": "text", "text": "THlvbiBvbiBGcmlkYXku" }
            ]
        }))
    );

    let messages = store
        .ai()
        .conversation_messages(chat.id()?)
        .await?
        .expect("the conversation's messages");
    let mut attachments = messages.attachments.clone();
    attachments.sort_unstable();
    assert_eq!(attachments, ["itinerary.txt", "notes.txt"]);
    Ok(())
}

/// The messages of a conversation after a handler round trip, at two detail levels; `None`
/// for a conversation that doesn't exist.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn conversation_messages_read_the_conversation() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;
    model.reply(Reply::tool_call(
        "call_temperature",
        "GetTemperature",
        &json!({ "City": "Paris" }),
    ));
    model.reply(Reply::json(
        &json!({ "Answer": "It is 21 degrees in Paris." }),
    ));
    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.handle("GetTemperature", |_: CityArgs| async {
        Ok::<_, Infallible>("21 degrees Celsius")
    })?;
    chat.set_user_prompt("How warm is it in Paris?")?;
    chat.run::<Answer>().await?;
    let id = chat.id()?.to_owned();

    let simple = store
        .ai()
        .conversation_messages(&id)
        .await?
        .expect("the conversation's messages");
    assert_eq!(simple.conversation_id.as_deref(), Some(id.as_str()));
    assert_eq!(simple.agent.as_deref(), Some(agent_id.as_str()));
    assert!(!simple.has_more_messages);
    let roles: Vec<&AiMessageRole> = simple.messages.iter().map(|m| &m.role).collect();
    assert_eq!(roles, [&AiMessageRole::User, &AiMessageRole::Assistant]);
    assert_eq!(
        simple.messages[0].content.as_deref(),
        Some("How warm is it in Paris?")
    );

    let detailed = store
        .ai()
        .conversation_messages_with_options(
            GetConversationMessagesOptions::new(&id)
                .detail_level(AiConversationDetailLevel::Detailed),
        )
        .await?
        .expect("the conversation's messages");
    let tool_calls: Vec<_> = detailed
        .messages
        .iter()
        .flat_map(|m| m.tool_calls.iter())
        .collect();
    assert_eq!(tool_calls.len(), 1);
    assert_eq!(tool_calls[0].id, "call_temperature");
    assert_eq!(tool_calls[0].name, "GetTemperature");
    assert_eq!(tool_calls[0].result.as_deref(), Some("21 degrees Celsius"));

    assert!(
        store
            .ai()
            .conversation_messages("chats/missing")
            .await?
            .is_none()
    );
    Ok(())
}

/// A failing handler: by default the error goes to the model and the run goes on; with
/// `RaiseImmediately` the run fails, the action stays pending, and it can be answered by hand.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_failing_handler_follows_its_error_strategy() -> TestResult {
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = setup().await?;

    // SendErrorsToModel (the default).
    model.reply(Reply::tool_call(
        "call_1",
        "GetTemperature",
        &json!({ "City": "Atlantis" }),
    ));
    model.reply(Reply::json(
        &json!({ "Answer": "I could not find Atlantis." }),
    ));
    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.handle("GetTemperature", |args: CityArgs| async move {
        Err::<String, _>(std::io::Error::other(format!(
            "no such city: {}",
            args.city
        )))
    })?;
    chat.set_user_prompt("How warm is it in Atlantis?")?;
    let answer = chat.run::<Answer>().await?;
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer.unwrap().answer, "I could not find Atlantis.");
    assert_eq!(
        tool_message(&model, 1, "call_1")["content"],
        "no such city: Atlantis"
    );

    // RaiseImmediately.
    model.reply(Reply::tool_call(
        "call_2",
        "GetTemperature",
        &json!({ "City": "Atlantis" }),
    ));
    model.reply(Reply::json(&json!({ "Answer": "Unknown, sorry." })));
    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    chat.handle("GetTemperature", |args: CityArgs| async move {
        Err::<String, _>(std::io::Error::other(format!(
            "no such city: {}",
            args.city
        )))
    })?
    .error_strategy(AiHandleErrorStrategy::RaiseImmediately);
    chat.set_user_prompt("How warm is it in Atlantis?")?;
    let error = chat.run::<Answer>().await.unwrap_err();
    match &error {
        Error::Callback {
            message, source, ..
        } => {
            assert!(message.contains("GetTemperature"), "{message}");
            assert_eq!(source.to_string(), "no such city: Atlantis");
        }
        other => panic!("expected a callback error: {other:?}"),
    }
    assert_eq!(chat.required_actions()?[0].tool_id, "call_2");
    assert_eq!(model.chat_requests().len(), 3);

    chat.add_action_response("call_2", "The city is unknown.")?;
    let answer = chat.run::<Answer>().await?;
    assert_eq!(answer.answer.unwrap().answer, "Unknown, sorry.");
    assert_eq!(
        tool_message(&model, 3, "call_2")["content"],
        "The city is unknown."
    );
    Ok(())
}

/// The blocking facade: a handler that uses the blocking API (it runs on its own thread,
/// outside the store's runtime) and a streamed answer.
#[cfg(feature = "blocking")]
#[test]
#[ignore = "requires a RavenDB server"]
fn blocking_conversations_run_handlers_that_use_the_blocking_api() -> TestResult {
    // The fake model and the test database live on a runtime of their own; the blocking store
    // is used from this thread, outside it.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let Setup {
        model,
        store,
        agent_id,
        _db,
    } = runtime.block_on(setup())?;
    runtime.block_on(async {
        let mut command = PutDocumentCommand::new(
            "temperatures/paris",
            None,
            &json!({ "City": "Paris", "Celsius": 19 }),
        )?;
        store
            .request_executor(None)?
            .execute(&mut command, None)
            .await
    })?;
    let store = ravendb_client::blocking::DocumentStore::builder()
        .urls(store.urls().to_vec())
        .database(store.database().expect("a database"))
        .initialize()?;

    model.reply(Reply::tool_call(
        "call_1",
        "GetTemperature",
        &json!({ "City": "Paris" }),
    ));
    model.reply(Reply::json(&json!({ "Answer": "19 degrees." })));
    let mut chat = store.ai().conversation(&agent_id, "chats/", None, None)?;
    let lookup = store.clone();
    chat.handle("GetTemperature", move |args: CityArgs| {
        let mut session = lookup.open_session()?;
        let id = format!("temperatures/{}", args.city.to_lowercase());
        let reading = session.load::<Value>(&id).wait()?;
        Ok::<_, ravendb_client::Error>(reading.map(|r| r.get()["Celsius"].clone()))
    })?;
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&chunks);
    chat.set_user_prompt("How warm is it in Paris?")?;
    let answer = chat.stream::<Answer, _, _>("Answer", move |chunk: String| {
        seen.lock().unwrap().push(chunk);
        Ok::<_, Infallible>(())
    })?;
    assert_eq!(answer.answer.unwrap().answer, "19 degrees.");
    assert_eq!(chunks.lock().unwrap().concat(), "19 degrees.");
    assert_eq!(tool_message(&model, 1, "call_1")["content"], "19");

    let messages = store
        .ai()
        .conversation_messages(chat.id()?)?
        .expect("the conversation's messages");
    assert_eq!(messages.messages.len(), 2);
    Ok(())
}
