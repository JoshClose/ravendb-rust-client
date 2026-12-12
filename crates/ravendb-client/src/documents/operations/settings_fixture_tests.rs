//! The expiration, refresh, data archival and transactions recording commands against the
//! requests the C# client builds (`tests/fixtures/commands/requests_document_settings.json`).

use super::data_archival::{ConfigureDataArchivalOperation, DataArchivalConfiguration};
use super::expiration::{ConfigureExpirationOperation, ExpirationConfiguration};
use super::fixture_support::{Fixtures, maintenance, node};
use super::refresh::{ConfigureRefreshOperation, RefreshConfiguration};
use super::transactions_recording::{
    ReplayTransactionsRecordingOperation, StartTransactionsRecordingOperation,
    StopTransactionsRecordingOperation,
};

#[test]
fn document_settings_requests_match_csharp() {
    let fixtures = Fixtures::new(include_str!(
        "../../../tests/fixtures/commands/requests_document_settings.json"
    ));
    let node = node();

    fixtures.check(
        "configure_expiration",
        &maintenance(ConfigureExpirationOperation::new(
            ExpirationConfiguration::new()
                .disabled(false)
                .delete_frequency_in_sec(60)
                .max_items_to_process(1000),
        )),
        &node,
    );
    fixtures.check(
        "configure_expiration_default",
        &maintenance(ConfigureExpirationOperation::new(
            ExpirationConfiguration::new().disabled(true),
        )),
        &node,
    );
    fixtures.check(
        "configure_refresh",
        &maintenance(ConfigureRefreshOperation::new(
            RefreshConfiguration::new()
                .refresh_frequency_in_sec(30)
                .max_items_to_process(500),
        )),
        &node,
    );
    fixtures.check(
        "configure_refresh_default",
        &maintenance(ConfigureRefreshOperation::new(RefreshConfiguration::new())),
        &node,
    );
    fixtures.check(
        "configure_data_archival",
        &maintenance(ConfigureDataArchivalOperation::new(
            DataArchivalConfiguration::new()
                .archive_frequency_in_sec(120)
                .max_items_to_process(10),
        )),
        &node,
    );
    fixtures.check(
        "configure_data_archival_default",
        &maintenance(ConfigureDataArchivalOperation::new(
            DataArchivalConfiguration::new(),
        )),
        &node,
    );
    fixtures.check(
        "start_transactions_recording",
        &maintenance(StartTransactionsRecordingOperation::new(
            "/tmp/recording é.log",
        )),
        &node,
    );
    fixtures.check(
        "stop_transactions_recording",
        &maintenance(StopTransactionsRecordingOperation::new()),
        &node,
    );
    fixtures.check(
        "replay_transactions_recording",
        &maintenance(ReplayTransactionsRecordingOperation::new(
            &b"recorded transactions"[..],
            5,
        )),
        &node,
    );

    fixtures.assert_all_checked();
}
