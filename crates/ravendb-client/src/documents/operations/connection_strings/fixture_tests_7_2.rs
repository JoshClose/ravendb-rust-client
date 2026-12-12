//! The 7.2-only cases of `connection_strings.json` (generator: `Etl72.cs`): Snowflake, Amazon
//! SQS and Azure Service Bus connection strings.

use super::check_dto;
use crate::documents::operations::connection_strings::{
    ConnectionStringType, GetConnectionStringsOperation, PutConnectionStringOperation,
    RemoveConnectionStringOperation,
};
use crate::documents::operations::etl::queue::{
    AmazonSqsConnectionSettings, AmazonSqsCredentials, AzureServiceBusConnectionSettings,
    AzureServiceBusEntraId, QueueConnectionString,
};
use crate::documents::operations::etl::snowflake::SnowflakeConnectionString;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};

pub(crate) fn snowflake() -> SnowflakeConnectionString {
    SnowflakeConnectionString::new(
        "snowflake-cs",
        "account=acc;user=etl;password=secret;db=Orders;schema=public;warehouse=wh",
    )
}

fn amazon_sqs() -> QueueConnectionString {
    QueueConnectionString::amazon_sqs(
        "sqs-cs",
        AmazonSqsConnectionSettings::with_basic(AmazonSqsCredentials::new(
            "access",
            "secret",
            "us-east-1",
        )),
    )
}

fn azure_service_bus_entra_id() -> QueueConnectionString {
    QueueConnectionString::azure_service_bus(
        "asb-entra",
        AzureServiceBusConnectionSettings::with_entra_id(AzureServiceBusEntraId::new(
            "ns.servicebus.windows.net",
            "tenant",
            "client",
            "secret",
        )),
    )
}

pub(super) fn check(fixtures: &Fixtures) {
    check_dto(fixtures, "snowflake", &snowflake(), false);
    check_dto(fixtures, "amazon_sqs", &amazon_sqs(), false);
    check_dto(
        fixtures,
        "amazon_sqs_passwordless",
        &QueueConnectionString::amazon_sqs(
            "sqs-passwordless",
            AmazonSqsConnectionSettings::passwordless(),
        ),
        false,
    );
    check_dto(
        fixtures,
        "azure_service_bus",
        &QueueConnectionString::azure_service_bus(
            "asb-cs",
            AzureServiceBusConnectionSettings::with_connection_string(
                "Endpoint=sb://ns.servicebus.windows.net/;SharedAccessKeyName=root;SharedAccessKey=key",
            ),
        ),
        false,
    );
    check_dto(
        fixtures,
        "azure_service_bus_entra_id",
        &azure_service_bus_entra_id(),
        false,
    );
    check_dto(
        fixtures,
        "azure_service_bus_passwordless",
        &QueueConnectionString::azure_service_bus(
            "asb-passwordless",
            AzureServiceBusConnectionSettings::passwordless("ns.servicebus.windows.net"),
        ),
        false,
    );

    fixtures.check(
        "put_snowflake",
        &maintenance(PutConnectionStringOperation::new(snowflake())),
    );
    fixtures.check(
        "put_amazon_sqs",
        &maintenance(PutConnectionStringOperation::new(amazon_sqs())),
    );
    fixtures.check(
        "put_azure_service_bus",
        &maintenance(PutConnectionStringOperation::new(
            azure_service_bus_entra_id(),
        )),
    );
    fixtures.check(
        "get_snowflake",
        &maintenance(GetConnectionStringsOperation::by_name(
            "snowflake-cs",
            ConnectionStringType::Snowflake,
        )),
    );
    fixtures.check(
        "get_ai",
        &maintenance(GetConnectionStringsOperation::by_name(
            "ai-cs",
            ConnectionStringType::Ai,
        )),
    );
    fixtures.check(
        "remove_snowflake",
        &maintenance(RemoveConnectionStringOperation::new(snowflake())),
    );
}
