//! Tests of the blocking conversation without a server: a test server answers each turn (see
//! the async conversation's tests, which cover the conversation itself). These check what the
//! facade adds: handlers run on threads outside the store's runtime, panics become errors, and
//! chunk callbacks run inline.

use super::*;
use crate::blocking::DocumentStore;
use crate::documents::ai::{AiConversationResult, AiHandleErrorStrategy};
use crate::documents::commands::batches::test_multipart::sent_parts;
use crate::exceptions::Error;
use crate::http::{RavenRequest, RavenResponse};
use http::{HeaderMap, StatusCode};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::convert::Infallible;

fn store() -> DocumentStore {
    DocumentStore::builder()
        .urls(["http://127.0.0.1:8080"])
        .database("db")
        .initialize()
        .unwrap()
}

/// A conversation whose turns get `replies` (the turns' results), in order; returns the
/// bodies of the requests it sent (the turn's JSON, the first part of the multipart body).
fn conversation(
    store: &DocumentStore,
    replies: Vec<Value>,
) -> (AiConversation, Arc<Mutex<Vec<String>>>) {
    let mut conversation = store
        .ai()
        .conversation("agents/1-A", "chats/", None, None)
        .unwrap();
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    let mut replies: VecDeque<Value> = replies.into();
    conversation
        .as_async_mut()
        .set_test_server(Box::new(move |request: &RavenRequest| {
            let body = sent_parts(request)[0].plain();
            seen.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&body).into_owned());
            let reply = replies.pop_front().expect("more turns than scripted");
            let body = if reply.get("Chunks").is_some() {
                let mut body: String = reply["Chunks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|chunk| format!("{chunk}\r\n"))
                    .collect();
                body.push_str(&format!("{}\r\n", reply["Result"]));
                body
            } else {
                reply.to_string()
            };
            RavenResponse::from_bytes(
                "http://127.0.0.1:8080/databases/db/ai/agent".to_owned(),
                StatusCode::OK,
                HeaderMap::new(),
                body,
            )
        }));
    (conversation, bodies)
}

fn done(answer: Value) -> Value {
    json!({ "ConversationId": "chats/1-A", "ChangeVector": "A:1", "Response": answer, "ActionRequests": [] })
}

fn actions(requests: &[(&str, &str)]) -> Value {
    let requests: Vec<Value> = requests
        .iter()
        .map(
            |(name, tool_id)| json!({ "Name": name, "ToolId": tool_id, "Arguments": r#"{"x":1}"# }),
        )
        .collect();
    json!({ "ConversationId": "chats/1-A", "ChangeVector": "A:2", "Response": null, "ActionRequests": requests })
}

#[test]
fn handlers_run_on_threads_outside_the_runtime() {
    let store = store();
    let (mut conversation, bodies) = conversation(
        &store,
        vec![
            actions(&[
                ("Typed", "t1"),
                ("NoArgs", "t2"),
                ("WithRequest", "t3"),
                ("Receive", "t4"),
                ("Other", "t5"),
            ]),
            done(json!({ "Answer": "done" })),
        ],
    );
    let outside = |name: &str| {
        // The blocking API needs a thread without a runtime context.
        assert!(
            tokio::runtime::Handle::try_current().is_err(),
            "{name} ran inside the runtime"
        );
        assert_eq!(thread::current().name(), Some("ravendb-ai-action"));
    };
    conversation
        .handle("Typed", move |args: Value| {
            outside("handle");
            Ok::<_, Infallible>(json!({ "x": args["x"] }))
        })
        .unwrap();
    conversation
        .handle_without_arguments("NoArgs", move || {
            outside("handle_without_arguments");
            Ok::<_, Infallible>("no args")
        })
        .unwrap();
    conversation
        .handle_with_request(
            "WithRequest",
            move |request: AiAgentActionRequest, _: Value| {
                outside("handle_with_request");
                Ok::<_, Infallible>(request.tool_id)
            },
        )
        .unwrap();
    let responder = conversation.responder();
    conversation
        .receive("Receive", move |request: AiAgentActionRequest, _: Value| {
            outside("receive");
            responder.add_action_response(&request.tool_id, "received")
        })
        .unwrap();
    conversation.on_unhandled_action(move |args: UnhandledActionEventArgs| {
        outside("on_unhandled_action");
        args.responder
            .add_action_response(&args.action.tool_id, "unhandled")
    });
    conversation.set_user_prompt("go").unwrap();
    let answer = conversation.run::<Value>().unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer, Some(json!({ "Answer": "done" })));
    assert_eq!(conversation.id().unwrap(), "chats/1-A");

    let bodies = bodies.lock().unwrap();
    let second = &bodies[1];
    for expected in [
        r#"{"ToolId":"t1","Content":"{\"x\":1}"}"#,
        r#"{"ToolId":"t2","Content":"no args"}"#,
        r#"{"ToolId":"t3","Content":"t3"}"#,
        r#"{"ToolId":"t4","Content":"received"}"#,
        r#"{"ToolId":"t5","Content":"unhandled"}"#,
    ] {
        assert!(second.contains(expected), "{expected} in {second}");
    }
}

#[test]
fn a_panicking_handler_fails_by_its_error_strategy() {
    let store = store();
    let (mut conversation, bodies) =
        conversation(&store, vec![actions(&[("Panics", "t1")]), done(json!({}))]);
    conversation
        .handle_without_arguments("Panics", || -> std::result::Result<String, Infallible> {
            panic!("out of order")
        })
        .unwrap();
    conversation.set_user_prompt("go").unwrap();
    conversation.run::<Value>().unwrap();
    assert!(
        bodies.lock().unwrap()[1]
            .contains(r#"{"ToolId":"t1","Content":"the action handler panicked: out of order"}"#)
    );

    let (mut conversation, _) = conversation_raising(&store);
    conversation.set_user_prompt("go").unwrap();
    let error = conversation.run::<Value>().unwrap_err();
    assert!(
        matches!(&error, Error::Callback { message, .. } if message.contains("out of order")),
        "{error:?}"
    );
}

fn conversation_raising(store: &DocumentStore) -> (AiConversation, Arc<Mutex<Vec<String>>>) {
    let (mut conversation, bodies) = conversation(store, vec![actions(&[("Panics", "t1")])]);
    conversation
        .handle_without_arguments("Panics", || -> std::result::Result<String, Infallible> {
            panic!("out of order")
        })
        .unwrap()
        .error_strategy(AiHandleErrorStrategy::RaiseImmediately);
    (conversation, bodies)
}

#[test]
fn chunk_callbacks_get_every_chunk() {
    let store = store();
    let (mut conversation, bodies) = conversation(
        &store,
        vec![json!({ "Chunks": ["Hel", "lo"], "Result": done(json!({ "Answer": "Hello" })) })],
    );
    let collected = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&collected);
    conversation.set_user_prompt("go").unwrap();
    let answer = conversation
        .stream::<Value, _, _>("Answer", move |chunk: String| {
            seen.lock().unwrap().push(chunk);
            Ok::<_, Infallible>(())
        })
        .unwrap();
    assert_eq!(*collected.lock().unwrap(), vec!["Hel", "lo"]);
    assert_eq!(answer.answer, Some(json!({ "Answer": "Hello" })));
    assert_eq!(bodies.lock().unwrap().len(), 1);
}

#[test]
fn conversations_need_ids() {
    let store = store();
    assert!(store.ai().conversation("", "chats/", None, None).is_err());
    let conversation = store
        .ai()
        .conversation("agents/1-A", "chats/", None, Some("A:1"))
        .unwrap()
        .debug(false)
        .cancel_pending_action_tools(false);
    assert!(conversation.id().is_err());
    assert_eq!(conversation.change_vector(), Some("A:1"));
    assert!(conversation.required_actions().is_err());
    assert!(format!("{conversation:?}").contains("agents/1-A"));
}
