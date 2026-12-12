//! Samples for the "Blocking API" page (`book/src/client-api/blocking.md`).

// ANCHOR: first_steps
use ravendb_client::blocking::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Employee {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub manager_id: Option<String>,
}

/// Opens a store, writes an employee and reads it back, all without an async runtime.
pub fn first_steps(url: &str, database: &str) -> Result<String> {
    let store = DocumentStore::builder()
        .urls([url])
        .database(database)
        .initialize()?;

    let mut session = store.open_session()?;
    let employee = session.store(Employee {
        id: None,
        name: "Nancy".into(),
        manager_id: None,
    })?;
    session.save_changes()?;
    let id = employee.id().expect("the session generated an id");

    let mut session = store.open_session()?;
    let loaded = session.load::<Employee>(&id).wait()?;
    Ok(loaded.expect("just stored").read().name.clone())
}
// ANCHOR_END: first_steps

// ANCHOR: builders
/// Loads an employee with their manager in one request.
pub fn employee_and_manager(
    store: &DocumentStore,
    id: &str,
) -> Result<Option<(Employee, Option<Employee>)>> {
    let mut session = store.open_session()?;
    // The async API awaits the builder; the blocking API calls `wait()`.
    let Some(employee) = session.load::<Employee>(id).include("ManagerId").wait()? else {
        return Ok(None);
    };
    let manager = match employee.read().manager_id.clone() {
        // Included: no second request.
        Some(manager_id) => session.load::<Employee>(manager_id).wait()?,
        None => None,
    };
    Ok(Some((employee.get(), manager.map(|m| m.get()))))
}
// ANCHOR_END: builders

// ANCHOR: queries
/// The names of the employees with this manager, and how many there are.
pub fn reports_of(store: &DocumentStore, manager_id: &str) -> Result<(Vec<String>, i32)> {
    let mut session = store.open_session()?;
    let reports = session
        .query::<Employee>()
        .where_equals("ManagerId", manager_id)
        .order_by("Name")
        .to_list()?;
    let count = session
        .query::<Employee>()
        .where_equals("ManagerId", manager_id)
        .count()?;
    let names = reports.iter().map(|e| e.read().name.clone()).collect();
    Ok((names, count))
}
// ANCHOR_END: queries

// ANCHOR: lazy
/// Two employees and the number of employees, in one request.
pub fn two_employees_and_a_count(
    store: &DocumentStore,
    first: &str,
    second: &str,
) -> Result<(bool, bool, i32)> {
    let mut session = store.open_session()?;
    let first = session.advanced().lazily().load::<Employee>(first);
    let second = session.advanced().lazily().load::<Employee>(second);
    let count = session.query::<Employee>().count_lazily();
    // The first `value` runs all three.
    Ok((
        first.value(&mut session)?.is_some(),
        second.value(&mut session)?.is_some(),
        count.value(&mut session)?,
    ))
}
// ANCHOR_END: lazy

// ANCHOR: streaming
/// Every employee's name, read while the server sends them.
pub fn all_names(store: &DocumentStore) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let stream = session
        .advanced()
        .stream_starts_with::<Employee>("employees/")
        .wait()?;
    // A stream is an Iterator of Result<StreamResult<T>>.
    stream
        .map(|result| result.map(|r| r.document.name))
        .collect()
}
// ANCHOR_END: streaming

// ANCHOR: bulk_insert
/// Inserts `count` employees in one bulk insert.
pub fn insert_employees(store: &DocumentStore, count: usize) -> Result<()> {
    let mut bulk_insert = store.bulk_insert()?;
    for i in 0..count {
        bulk_insert.store(&Employee {
            id: None,
            name: format!("Employee {i}"),
            manager_id: None,
        })?;
    }
    bulk_insert.finish()
}
// ANCHOR_END: bulk_insert

// ANCHOR: changes_iterator
use std::time::Duration;

/// Waits up to `timeout` for the next change to an employee.
pub fn next_employee_change(store: &DocumentStore, timeout: Duration) -> Result<Option<String>> {
    let changes = store.changes(None)?;
    let mut employees = changes.for_documents_in_collection("Employees")?;
    employees.ensure_subscribed_now()?;
    // `next()` blocks until a change arrives; `next_timeout` gives up after a while.
    match employees.next_timeout(timeout) {
        Ok(change) => Ok(change?.id),
        Err(_timed_out_or_closed) => Ok(None),
    }
}
// ANCHOR_END: changes_iterator

// ANCHOR: changes_callback
use ravendb_client::blocking::documents::changes::ChangesObserver;

/// Prints every change to an employee on a background thread until the returned observer
/// is dropped.
pub fn print_employee_changes(store: &DocumentStore) -> Result<ChangesObserver> {
    let changes = store.changes(None)?;
    let employees = changes.for_documents_in_collection("Employees")?;
    employees.ensure_subscribed_now()?;
    let store = store.clone();
    Ok(employees.subscribe(move |change| match change {
        Ok(change) => {
            // The callback runs on its own thread, outside the runtime: it may use the
            // blocking API.
            let id = change.id.unwrap_or_default();
            let mut session = store.open_session().expect("a session");
            if let Ok(Some(employee)) = session.load::<Employee>(&id).wait() {
                println!("{id} is now {}", employee.read().name);
            }
        }
        Err(error) => eprintln!("changes failed: {error}"),
    }))
}
// ANCHOR_END: changes_callback

// ANCHOR: subscription
use ravendb_client::documents::subscriptions::{
    SubscriptionCreationOptions, SubscriptionWorkerOptions,
};
use std::sync::mpsc;

/// Processes the employees with a subscription worker; sends each name to `names` and stops
/// once `stop` receives a message.
pub fn process_employees(
    store: &DocumentStore,
    names: mpsc::Sender<String>,
    stop: mpsc::Receiver<()>,
) -> Result<()> {
    let subscriptions = store.subscriptions();
    let name = subscriptions.create_for::<Employee>(SubscriptionCreationOptions::new())?;
    let worker =
        subscriptions.subscription_worker::<Employee>(SubscriptionWorkerOptions::new(name))?;
    // The processor runs on a thread of its own; the batch is acknowledged when it
    // returns Ok.
    let run = worker.run(move |batch| {
        for item in batch.items() {
            let _ = names.send(item.result()?.read().name.clone());
        }
        Ok::<_, Error>(())
    });
    let _ = stop.recv();
    worker.close();
    run.wait()
}
// ANCHOR_END: subscription

// ANCHOR: escape_hatch
use ravendb_client::documents::smuggler::DatabaseSmugglerExportOptions;
use std::path::Path;

/// Exports the database to a file with the async smuggler, which has no blocking form.
pub fn export_to_file(store: &DocumentStore, file: &Path) -> Result<()> {
    let smuggler = store.as_async().smuggler();
    let options = DatabaseSmugglerExportOptions::new();
    store.block_on(async {
        let export = smuggler.export(&options, file).await?;
        export.wait_for_completion().await?;
        Ok(())
    })
}
// ANCHOR_END: escape_hatch

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::blocking::DocumentStoreBuilder;

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    fn database()
    -> std::result::Result<ravendb_test_driver::TestDatabase, Box<dyn std::error::Error>> {
        let setup = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(setup.block_on(ravendb_test_driver::database())?)
    }

    fn employee(name: &str, manager_id: Option<&str>) -> Employee {
        Employee {
            id: None,
            name: name.into(),
            manager_id: manager_id.map(str::to_owned),
        }
    }

    // Blocking calls must come from a thread without a Tokio runtime: a plain `#[test]`.
    #[test]
    #[ignore = "requires a RavenDB server"]
    fn the_samples_run() -> TestResult {
        let db = database()?;
        assert_eq!(first_steps(db.server_url(), db.name())?, "Nancy");
        let store = DocumentStoreBuilder::from(db.store_builder()?).initialize()?;

        let mut session = store.open_session()?;
        session.store_with_id(employee("Andrew", None), "employees/andrew")?;
        session.store_with_id(
            employee("Janet", Some("employees/andrew")),
            "employees/janet",
        )?;
        session.store_with_id(
            employee("Margaret", Some("employees/andrew")),
            "employees/margaret",
        )?;
        session.save_changes()?;

        let (janet, manager) = employee_and_manager(&store, "employees/janet")?.expect("stored");
        assert_eq!(janet.name, "Janet");
        assert_eq!(manager.map(|m| m.name).as_deref(), Some("Andrew"));
        assert!(employee_and_manager(&store, "employees/nobody")?.is_none());

        let mut session = store.open_session()?;
        session
            .query::<Employee>()
            .wait_for_non_stale_results(None)
            .count()?;
        let (names, count) = reports_of(&store, "employees/andrew")?;
        assert_eq!(names, ["Janet", "Margaret"]);
        assert_eq!(count, 2);

        assert_eq!(
            two_employees_and_a_count(&store, "employees/andrew", "employees/nobody")?,
            (true, false, 4)
        );
        assert_eq!(all_names(&store)?.len(), 4);
        insert_employees(&store, 10)?;
        assert_eq!(all_names(&store)?.len(), 14);

        // The changes samples: the iterator times out, then the callback sees a change.
        assert_eq!(
            next_employee_change(&store, Duration::from_millis(200))?,
            None
        );
        let observer = print_employee_changes(&store)?;
        let mut session = store.open_session()?;
        session.store_with_id(employee("Steven", None), "employees/steven")?;
        session.save_changes()?;
        drop(observer);

        let (names, received) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let worker = {
            let store = store.clone();
            std::thread::spawn(move || process_employees(&store, names, stopped))
        };
        let mut seen = 0;
        while seen < 15 {
            received.recv_timeout(Duration::from_secs(30))?;
            seen += 1;
        }
        stop.send(())?;
        worker.join().expect("the worker thread")?;

        let file = std::env::temp_dir().join(format!("{}.ravendbdump", db.name()));
        export_to_file(&store, &file)?;
        assert!(file.metadata()?.len() > 0);
        std::fs::remove_file(&file)?;
        Ok(())
    }
}
