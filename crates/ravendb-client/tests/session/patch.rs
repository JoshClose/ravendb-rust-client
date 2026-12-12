//! Patches built by the session (`patch`, `increment`, `add_or_patch`, …). Ported from the
//! Node.js client's test/Ported/FirstClassPatchTest.ts and
//! test/Ported/Session/AddOrPatchTest.ts (MIT). The tests run with the conventions' default
//! `SessionPatchBehavior::JsonPatch`;
//! `both_patch_behaviors_change_documents_the_same_way` compares it with JavaScript patches.

use super::common::*;
use ravendb_client::documents::conventions::SessionPatchBehavior;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DOC_ID: &str = "users/1-A";

/// The tests' `User`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
struct User {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    stuff: Vec<Option<Stuff>>,
    #[serde(default)]
    last_login: Option<String>,
    #[serde(default)]
    numbers: Vec<i64>,
    #[serde(default)]
    first_name: Option<String>,
    #[serde(default)]
    last_name: Option<String>,
    #[serde(default)]
    login_times: Vec<String>,
    #[serde(default)]
    login_count: i64,
    #[serde(default)]
    scores: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Stuff {
    #[serde(default)]
    key: i64,
    #[serde(default)]
    phone: Option<String>,
}

fn stuff(key: i64) -> Option<Stuff> {
    Some(Stuff { key, phone: None })
}

async fn store_user(store: &DocumentStore, user: User) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(user, DOC_ID)?;
    session.save_changes().await?;
    Ok(())
}

async fn load_user(store: &DocumentStore) -> Result<Doc<User>, Box<dyn std::error::Error>> {
    let mut session = store.open_session()?;
    Ok(session.load::<User>(DOC_ID).await?.ok_or("users/1-A")?)
}

// --- FirstClassPatchTest.ts -------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_patch() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            numbers: vec![66],
            stuff: vec![stuff(6), None, None],
            ..User::default()
        },
    )
    .await?;
    {
        let loaded = load_user(&store).await?;
        let loaded = loaded.read();
        assert_eq!(loaded.stuff.len(), 3);
        assert_eq!(loaded.stuff[0].as_ref().map(|s| s.key), Some(6));
        assert!(loaded.stuff[1].is_none());
    }

    let now = "2026-12-11T10:00:00.0000000Z";
    {
        let mut session = store.open_session()?;
        session.advanced().patch(DOC_ID, "Numbers[0]", &31)?;
        session.advanced().patch(DOC_ID, "LastLogin", now)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let loaded = session.load::<User>(DOC_ID).await?.expect("users/1-A");
        assert_eq!(loaded.read().numbers[0], 31);
        assert_eq!(loaded.read().last_login.as_deref(), Some(now));
        session
            .advanced()
            .patch_entity(&loaded, "Stuff[0].Phone", "123456")?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(
        loaded.read().stuff[0].as_ref().unwrap().phone.as_deref(),
        Some("123456")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_patch_and_modify() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            numbers: vec![66],
            ..User::default()
        },
    )
    .await?;
    let mut session = store.open_session()?;
    let loaded = session.load::<User>(DOC_ID).await?.expect("users/1-A");
    loaded.write().numbers[0] = 1;
    session.advanced().patch_entity(&loaded, "Numbers[0]", &2)?;
    // The document changed and is patched in the same session: refused.
    let error = session.save_changes().await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert!(
        error.to_string().contains(
            "document users/1-A has been modified by the session and is also taking part in deferred"
        ),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_patch_complex() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            stuff: vec![stuff(6), None, None],
            ..User::default()
        },
    )
    .await?;
    {
        let mut session = store.open_session()?;
        session.advanced().patch(
            DOC_ID,
            "Stuff[1]",
            &Stuff {
                key: 4,
                phone: Some("9255864406".to_owned()),
            },
        )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let loaded = session.load::<User>(DOC_ID).await?.expect("users/1-A");
        assert_eq!(
            loaded.read().stuff[1],
            Some(Stuff {
                key: 4,
                phone: Some("9255864406".to_owned())
            })
        );
        session.advanced().patch_entity(
            &loaded,
            "Stuff[2]",
            &serde_json::json!({ "Key": 5, "Phone": "9255864406", "Extra": { "Name": "John" } }),
        )?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(loaded.read().stuff[2].as_ref().unwrap().key, 5);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_to_array() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            numbers: vec![66],
            stuff: vec![stuff(6)],
            ..User::default()
        },
    )
    .await?;
    {
        let mut session = store.open_session()?;
        session
            .advanced()
            .patch_array(DOC_ID, "Numbers", |numbers| numbers.push(&3))?;
        session.advanced().patch_array(DOC_ID, "Stuff", |stuff| {
            stuff.push(&Stuff {
                key: 75,
                phone: None,
            })
        })?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let loaded = session.load::<User>(DOC_ID).await?.expect("users/1-A");
        assert_eq!(loaded.read().numbers, [66, 3]);
        assert_eq!(loaded.read().stuff[1].as_ref().unwrap().key, 75);
        session
            .advanced()
            .patch_array_entity(&loaded, "Numbers", |numbers| {
                numbers.push_many([101, 102, 103])
            })?;
        session
            .advanced()
            .patch_array_entity(&loaded, "Stuff", |stuff| {
                stuff
                    .push(&Stuff {
                        key: 102,
                        phone: None,
                    })
                    .push(&Stuff {
                        key: 0,
                        phone: Some("123456".to_owned()),
                    })
            })?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let loaded = session.load::<User>(DOC_ID).await?.expect("users/1-A");
        assert_eq!(loaded.read().numbers, [66, 3, 101, 102, 103]);
        assert_eq!(loaded.read().stuff.len(), 4);
        assert_eq!(
            loaded.read().stuff[3].as_ref().unwrap().phone.as_deref(),
            Some("123456")
        );
        session
            .advanced()
            .patch_array_entity(&loaded, "Numbers", |numbers| {
                numbers.push_many([201, 202, 203])
            })?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(loaded.read().numbers, [66, 3, 101, 102, 103, 201, 202, 203]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_remove_from_array() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            numbers: vec![1, 2, 3],
            stuff: vec![
                stuff(6),
                Some(Stuff {
                    key: 0,
                    phone: Some("123456".to_owned()),
                }),
            ],
            ..User::default()
        },
    )
    .await?;
    {
        let mut session = store.open_session()?;
        session
            .advanced()
            .patch_array(DOC_ID, "Numbers", |numbers| numbers.remove_at(1))?;
        session
            .advanced()
            .patch_array(DOC_ID, "Stuff", |stuff| stuff.remove_at(0))?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(loaded.read().numbers, [1, 3]);
    assert_eq!(loaded.read().stuff.len(), 1);
    assert_eq!(
        loaded.read().stuff[0].as_ref().unwrap().phone.as_deref(),
        Some("123456")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_remove_all_matching_items() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            numbers: vec![1, 5, 2, 7],
            ..User::default()
        },
    )
    .await?;
    {
        let mut session = store.open_session()?;
        session
            .advanced()
            .patch_array(DOC_ID, "Numbers", |numbers| {
                numbers.remove_all("x", "x > 3")
            })?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(loaded.read().numbers, [1, 2]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_increment() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            numbers: vec![66],
            stuff: vec![stuff(6)],
            ..User::default()
        },
    )
    .await?;
    {
        let mut session = store.open_session()?;
        session.advanced().increment(DOC_ID, "Numbers[0]", &1)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let loaded = session.load::<User>(DOC_ID).await?.expect("users/1-A");
        assert_eq!(loaded.read().numbers[0], 67);
        session
            .advanced()
            .increment_entity(&loaded, "Stuff[0].Key", &-3)?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(loaded.read().stuff[0].as_ref().unwrap().key, 3);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_merge_patch_calls() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let doc_id_2 = "users/2-A";
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            User {
                numbers: vec![66],
                stuff: vec![stuff(6), None, None],
                ..User::default()
            },
            DOC_ID,
        )?;
        session.store_with_id(
            User {
                numbers: vec![1, 2, 3],
                stuff: vec![stuff(6), None, None],
                ..User::default()
            },
            doc_id_2,
        )?;
        session.save_changes().await?;
    }
    let now = "2026-12-11T10:00:00.0000000Z";
    {
        let mut session = store.open_session()?;
        let advanced = session.advanced();
        advanced.patch(DOC_ID, "Numbers[0]", &31)?;
        assert_eq!(advanced.deferred_commands_count(), 1);
        advanced.patch(DOC_ID, "LastLogin", now)?;
        assert_eq!(advanced.deferred_commands_count(), 1);
        advanced.patch(doc_id_2, "Numbers[0]", &123)?;
        assert_eq!(advanced.deferred_commands_count(), 2);
        advanced.patch(doc_id_2, "LastLogin", now)?;
        assert_eq!(advanced.deferred_commands_count(), 2);
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let advanced = session.advanced();
        advanced.increment(DOC_ID, "Numbers[0]", &1)?;
        assert_eq!(advanced.deferred_commands_count(), 1);
        advanced.patch_array(DOC_ID, "Numbers", |numbers| numbers.push(&77))?;
        assert_eq!(advanced.deferred_commands_count(), 1);
        advanced.patch_array(DOC_ID, "Numbers", |numbers| numbers.push(&88))?;
        assert_eq!(advanced.deferred_commands_count(), 1);
        advanced.patch_array(DOC_ID, "Numbers", |numbers| numbers.remove_at(1))?;
        assert_eq!(advanced.deferred_commands_count(), 1);
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    let mut session = store.open_session()?;
    let first = session.load::<User>(DOC_ID).await?.expect("users/1-A");
    assert_eq!(first.read().numbers, [32, 88]);
    assert_eq!(first.read().last_login.as_deref(), Some(now));
    let second = session.load::<User>(doc_id_2).await?.expect("users/2-A");
    assert_eq!(second.read().numbers, [123, 2, 3]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_patch_a_dictionary() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(
        &store,
        User {
            scores: BTreeMap::from([("Losses".to_owned(), 2), ("Draws".to_owned(), 1)]),
            ..User::default()
        },
    )
    .await?;
    {
        let mut session = store.open_session()?;
        session
            .advanced()
            .patch_dictionary(DOC_ID, "Scores", |scores| {
                scores.add("Wins", &3).remove("Losses")
            })?;
        session.save_changes().await?;
    }
    let loaded = load_user(&store).await?;
    assert_eq!(
        loaded.read().scores,
        BTreeMap::from([("Draws".to_owned(), 1), ("Wins".to_owned(), 3)])
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn both_patch_behaviors_change_documents_the_same_way() -> TestResult {
    let db = database().await?;
    let mut results = Vec::new();
    for behavior in [
        SessionPatchBehavior::JsonPatch,
        SessionPatchBehavior::JavaScript,
    ] {
        let store = store_with(&db, |c| c.session_patch_behavior(behavior))?;
        store_user(
            &store,
            User {
                numbers: vec![1, 2, 3],
                stuff: vec![stuff(6), stuff(7)],
                scores: BTreeMap::from([("Losses".to_owned(), 2)]),
                ..User::default()
            },
        )
        .await?;
        let mut session = store.open_session()?;
        let user = session.load::<User>(DOC_ID).await?.expect("users/1-A");
        let advanced = session.advanced();
        advanced.patch_entity(&user, "FirstName", "Jane")?;
        advanced.patch_entity(&user, "LastName", &None::<String>)?;
        advanced.patch_entity(&user, "Numbers[1]", &20)?;
        advanced.patch_entity(&user, "Stuff[1].Phone", "555")?;
        advanced.patch_array_entity(&user, "Numbers", |numbers| {
            numbers.remove_at(0).push_many([4, 5])
        })?;
        advanced.patch_dictionary_entity(&user, "Scores", |scores| {
            scores.add("Wins/Draws", &3).remove("Losses")
        })?;
        // An object value: JavaScript whatever the conventions say.
        advanced.patch_entity(
            &user,
            "Stuff[0]",
            &Stuff {
                key: 60,
                phone: None,
            },
        )?;
        session.save_changes().await?;
        // The patched document flows into the tracked entity.
        assert_eq!(
            user.read().first_name.as_deref(),
            Some("Jane"),
            "{behavior}"
        );
        let user = load_user(&store).await?;
        let user = user.read().clone();
        assert_eq!(user.first_name.as_deref(), Some("Jane"), "{behavior}");
        assert_eq!(user.last_name, None, "{behavior}");
        assert_eq!(user.numbers, [20, 3, 4, 5], "{behavior}");
        assert_eq!(
            user.stuff,
            [
                Some(Stuff {
                    key: 60,
                    phone: None
                }),
                Some(Stuff {
                    key: 7,
                    phone: Some("555".to_owned())
                }),
            ],
            "{behavior}"
        );
        assert_eq!(
            user.scores,
            BTreeMap::from([("Wins/Draws".to_owned(), 3)]),
            "{behavior}"
        );
        results.push(user.numbers);
        store.close().await;
    }
    assert_eq!(results[0], results[1]);
    Ok(())
}

// --- AddOrPatchTest.ts ------------------------------------------------------------------------

fn hibernating_rhinos(last_login: &str) -> User {
    User {
        first_name: Some("Hibernating".to_owned()),
        last_name: Some("Rhinos".to_owned()),
        last_login: Some(last_login.to_owned()),
        ..User::default()
    }
}

const D1993: &str = "1993-12-11T00:00:00.0000000Z";
const D2000: &str = "2000-12-11T00:00:00.0000000Z";
const EPOCH: &str = "1970-01-01T00:00:00.0000000Z";

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_or_patch() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = "users/1";
    {
        let mut session = store.open_session()?;
        session.store_with_id(hibernating_rhinos("2026-12-11T00:00:00.0000000Z"), id)?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    {
        // Exists: patched.
        let mut session = store.open_session()?;
        let new_user = hibernating_rhinos("2026-12-11T01:00:00.0000000Z");
        session
            .advanced()
            .add_or_patch(id, &new_user, "LastLogin", D1993)?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
        let user = session.load::<User>(id).await?.expect("users/1");
        assert_eq!(user.read().last_login.as_deref(), Some(D1993));
        session.delete(&user)?;
        session.save_changes().await?;
    }
    {
        // Missing: created from the entity, in the right collection.
        let mut session = store.open_session()?;
        let new_user = hibernating_rhinos(EPOCH);
        session
            .advanced()
            .add_or_patch(id, &new_user, "LastLogin", D1993)?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
        let user = session.load::<User>(id).await?.expect("users/1");
        assert_eq!(user.read().first_name.as_deref(), Some("Hibernating"));
        assert_eq!(user.read().last_name.as_deref(), Some("Rhinos"));
        assert_eq!(user.read().last_login.as_deref(), Some(EPOCH));
        assert_eq!(
            session
                .advanced()
                .metadata_for(&user)?
                .get_string("@collection"),
            Some("Users")
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_or_patch_add_item_to_an_existing_array() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = "users/1";
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            User {
                first_name: Some("Hibernating".to_owned()),
                last_name: Some("Rhinos".to_owned()),
                login_times: vec![D2000.to_owned()],
                ..User::default()
            },
            id,
        )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let new_user = User {
            login_times: vec!["2026-12-11T00:00:00.0000000Z".to_owned()],
            ..hibernating_rhinos(EPOCH)
        };
        session
            .advanced()
            .add_or_patch_array(id, &new_user, "LoginTimes", |times| {
                times.push_many([D1993, D2000])
            })?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
        let user = session.load::<User>(id).await?.expect("users/1");
        assert_eq!(user.read().login_times.len(), 3);
        session.delete(&user)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let now = "2026-12-11T02:00:00.0000000Z";
        let new_user = User {
            first_name: Some("Rhinos".to_owned()),
            last_name: Some("Hibernating".to_owned()),
            last_login: Some(now.to_owned()),
            ..User::default()
        };
        session
            .advanced()
            .add_or_patch(id, &new_user, "LastLogin", D1993)?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
        let user = session.load::<User>(id).await?.expect("users/1");
        assert_eq!(user.read().last_name.as_deref(), Some("Hibernating"));
        assert_eq!(user.read().first_name.as_deref(), Some("Rhinos"));
        assert_eq!(user.read().last_login.as_deref(), Some(now));
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_or_patch_increment() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = "users/1";
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            User {
                login_count: 1,
                ..hibernating_rhinos(EPOCH)
            },
            id,
        )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let new_user = hibernating_rhinos(EPOCH);
        session
            .advanced()
            .add_or_increment(id, &new_user, "LoginCount", &3)?;
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1);
        let user = session.load::<User>(id).await?.expect("users/1");
        assert_eq!(user.read().login_count, 4);
        session.delete(&user)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let new_user = User {
            login_count: 7,
            ..hibernating_rhinos(EPOCH)
        };
        session
            .advanced()
            .add_or_increment(id, &new_user, "LoginCount", &3)?;
        session.save_changes().await?;
        let user = session.load::<User>(id).await?.expect("users/1");
        assert_eq!(user.read().login_count, 7);
        assert_eq!(user.read().first_name.as_deref(), Some("Hibernating"));
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn patching_an_entity_the_session_does_not_track_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let mut other = store.open_session()?;
    let untracked = other.store_with_id(User::default(), "users/9")?;
    let error = session
        .advanced()
        .patch_entity(&untracked, "Numbers", &[1])
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    Ok(())
}
