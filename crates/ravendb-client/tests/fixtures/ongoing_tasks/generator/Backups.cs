using System.IO.Compression;
using Raven.Client.Documents.Operations.Backups;
using Raven.Client.Documents.Operations.Backups.Sharding;
using Raven.Client.ServerWide.Operations;
using Sparrow.Backups;

public static class Backups
{
    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;
        var utc = DateTimeKind.Utc;

        // ---------------------------------------------------------------- destination settings
        fx.Dynamic("local_settings", new LocalSettings { FolderPath = "/tmp/backups", ShardNumber = 1 }.ToJson());
        var s3 = new S3Settings
        {
            AwsAccessKey = "access",
            AwsSecretKey = "secret",
            AwsRegionName = "eu-west-1",
            BucketName = "bucket",
            RemoteFolderName = "folder",
            ForcePathStyle = true,
            GetBackupConfigurationScript = new GetBackupConfigurationScript { Exec = "/bin/get-settings", Arguments = "--s3" },
        };
        fx.Dynamic("s3_settings", s3.ToJson());
        s3.StorageClass = S3StorageClass.GlacierInstantRetrieval;
        fx.Dynamic("s3_settings_storage_class", s3.ToJson());
        fx.Dynamic("glacier_settings", new GlacierSettings { VaultName = "vault", AwsSessionToken = "token" }.ToJson());
        fx.Dynamic("azure_settings", new AzureSettings { StorageContainer = "container", AccountName = "account", SasToken = "sas", Disabled = true }.ToJson());
        fx.Dynamic("ftp_settings", new FtpSettings { Url = "ftp://host/backups", UserName = "user", Password = "password" }.ToJson());
        fx.Dynamic("google_cloud_settings", new GoogleCloudSettings { BucketName = "bucket", GoogleCredentialsJson = "{}" }.ToJson());

        // The default serializer (what the commands send) for each destination.
        fx.Serialized("local_settings_serialized", new LocalSettings { FolderPath = "/tmp/backups", ShardNumber = 1 });
        fx.Serialized("s3_settings_serialized", s3);
        fx.Serialized("s3_settings_no_storage_class_serialized", new S3Settings { BucketName = "bucket" });
        fx.Serialized("glacier_settings_serialized", new GlacierSettings { VaultName = "vault", AwsSessionToken = "token" });
        fx.Serialized("azure_settings_serialized", new AzureSettings { StorageContainer = "container", AccountName = "account", SasToken = "sas", Disabled = true });
        fx.Serialized("ftp_settings_serialized", new FtpSettings { Url = "ftp://host/backups", UserName = "user", Password = "password" });
        fx.Serialized("google_cloud_settings_serialized", new GoogleCloudSettings { BucketName = "bucket", GoogleCredentialsJson = "{}" });

        // ---------------------------------------------------------------- configurations
        PeriodicBackupConfiguration Full() => new()
        {
            Name = "nightly",
            TaskId = 12,
            Disabled = true,
            MentorNode = "A",
            PinToMentorNode = true,
            BackupType = BackupType.Snapshot,
            BackupUploadMode = BackupUploadMode.DirectUpload,
            SnapshotSettings = new SnapshotSettings { CompressionAlgorithm = SnapshotBackupCompressionAlgorithm.Deflate, CompressionLevel = CompressionLevel.SmallestSize, ExcludeIndexes = true },
            BackupEncryptionSettings = new BackupEncryptionSettings { Key = "a2V5", EncryptionMode = EncryptionMode.UseProvidedKey },
            MaxReadOpsPerSecond = 100,
            FullBackupFrequency = "0 2 * * *",
            IncrementalBackupFrequency = "*/10 * * * *",
            RetentionPolicy = new RetentionPolicy { Disabled = false, MinimumBackupAgeToKeep = TimeSpan.FromDays(3).Add(TimeSpan.FromHours(4)) },
            CreatedAt = new DateTime(2026, 12, 11, 10, 15, 30, utc).AddTicks(1234567),
            LocalSettings = new LocalSettings { FolderPath = "/tmp/backups" },
            S3Settings = new S3Settings { BucketName = "bucket", AwsRegionName = "us-east-1", StorageClass = S3StorageClass.Standard },
            GlacierSettings = new GlacierSettings { VaultName = "vault" },
            AzureSettings = new AzureSettings { StorageContainer = "container" },
            FtpSettings = new FtpSettings { Url = "ftp://host" },
            GoogleCloudSettings = new GoogleCloudSettings { BucketName = "gcs" },
        };
        fx.Dynamic("periodic_backup_full", Full().ToJson());
        fx.Serialized("periodic_backup_full_serialized", Full());
        fx.Serialized("periodic_backup_default_serialized", new PeriodicBackupConfiguration());
        fx.Dynamic("periodic_backup_default", new PeriodicBackupConfiguration().ToJson());
        fx.Serialized("backup_configuration_serialized", new BackupConfiguration { LocalSettings = new LocalSettings { FolderPath = "/tmp/b" } });
        fx.Dynamic("snapshot_settings_default", new SnapshotSettings().ToJson());
        fx.Dynamic("retention_policy", new RetentionPolicy { MinimumBackupAgeToKeep = TimeSpan.FromMinutes(90) }.ToJson());
        fx.Dynamic("backup_encryption_settings_default", new BackupEncryptionSettings().ToJson());

        await fx.Case("update_periodic_backup", () => new UpdatePeriodicBackupOperation(Full()).GetCommand(c, ctx));
        await fx.Case("update_periodic_backup_local", () => new UpdatePeriodicBackupOperation(new PeriodicBackupConfiguration
        {
            Name = "local",
            FullBackupFrequency = "0 2 * * *",
            LocalSettings = new LocalSettings { FolderPath = "/tmp/backups/db" },
        }).GetCommand(c, ctx));
        await fx.Case("update_periodic_backup_null", () => new UpdatePeriodicBackupOperation(null).GetCommand(c, ctx));

        await fx.Case("start_backup_full", () => new StartBackupOperation(true, 12).GetCommand(c, ctx));
        await fx.Case("start_backup_incremental", () => new StartBackupOperation(false, 13).GetCommand(c, ctx));

        await fx.Case("backup_operation", () => new BackupOperation(new BackupConfiguration
        {
            BackupType = BackupType.Backup,
            LocalSettings = new LocalSettings { FolderPath = "/tmp/backups/one-time" },
        }).GetCommand(c, ctx));
        await fx.Case("backup_operation_full", () => new BackupOperation(Full()).GetCommand(c, ctx));
        await fx.Case("backup_operation_no_destination", () => new BackupOperation(new BackupConfiguration { LocalSettings = new LocalSettings { FolderPath = "/x", Disabled = true } }).GetCommand(c, ctx));
        await fx.Case("backup_operation_null", () => new BackupOperation(null).GetCommand(c, ctx));

        await fx.Case("delay_backup", () => new DelayBackupOperation(5, TimeSpan.FromMinutes(30)).GetCommand(c, ctx));
        await fx.Case("delay_backup_days", () => new DelayBackupOperation(6, TimeSpan.FromDays(1).Add(TimeSpan.FromMilliseconds(1500))).GetCommand(c, ctx));

        await fx.Case("get_periodic_backup_status", () => new GetPeriodicBackupStatusOperation(12).GetCommand(c, ctx));
        await fx.Case("get_sharded_periodic_backup_status", () => new GetShardedPeriodicBackupStatusOperation(12).GetCommand(c, ctx));

        // ---------------------------------------------------------------- restore
        await fx.Case("restore_local", () => new RestoreBackupOperation(new RestoreBackupConfiguration
        {
            DatabaseName = "restored",
            BackupLocation = "/tmp/backups/db",
        }).GetCommand(c, ctx));
        await fx.Case("restore_local_full", () => new RestoreBackupOperation(new RestoreBackupConfiguration
        {
            DatabaseName = "restored",
            BackupLocation = "/tmp/backups/db",
            LastFileNameToRestore = "2026-12-11-10-15-30.ravendb-full-backup",
            DataDirectory = "/data/restored",
            EncryptionKey = "a2V5",
            DisableOngoingTasks = true,
            SkipIndexes = true,
            MaxReadOpsPerSecond = 50,
            BackupEncryptionSettings = new BackupEncryptionSettings { Key = "a2V5", EncryptionMode = EncryptionMode.UseDatabaseKey },
            ShardRestoreSettings = new ShardedRestoreSettings
            {
                Shards = new Dictionary<int, SingleShardRestoreSetting>
                {
                    [0] = new() { ShardNumber = 0, NodeTag = "A", FolderName = "shard0", LastFileNameToRestore = "f0" },
                    [1] = new() { ShardNumber = 1, NodeTag = "B", FolderName = "shard1" },
                },
            },
        }, "B").GetCommand(c, ctx));
        await fx.Case("restore_s3", () => new RestoreBackupOperation(new RestoreFromS3Configuration
        {
            DatabaseName = "restored",
            Settings = new S3Settings { BucketName = "bucket", AwsAccessKey = "a", AwsSecretKey = "s", AwsRegionName = "eu-west-1", RemoteFolderName = "db" },
        }).GetCommand(c, ctx));
        await fx.Case("restore_azure", () => new RestoreBackupOperation(new RestoreFromAzureConfiguration
        {
            DatabaseName = "restored",
            Settings = new AzureSettings { StorageContainer = "container", AccountName = "acc", AccountKey = "key" },
        }).GetCommand(c, ctx));
        await fx.Case("restore_google_cloud", () => new RestoreBackupOperation(new RestoreFromGoogleCloudConfiguration
        {
            DatabaseName = "restored",
            Settings = new GoogleCloudSettings { BucketName = "bucket", GoogleCredentialsJson = "{}" },
        }).GetCommand(c, ctx));
        await fx.Case("restore_null", () => new RestoreBackupOperation(null).GetCommand(c, ctx));

        fx.Dynamic("restore_local_to_json", new RestoreBackupConfiguration { DatabaseName = "restored", BackupLocation = "/tmp/b" }.ToJson());

        // ---------------------------------------------------------------- statuses
        var status = new PeriodicBackupStatus
        {
            TaskId = 12,
            BackupType = BackupType.Backup,
            IsFull = true,
            NodeTag = "A",
            LastFullBackup = new DateTime(2026, 12, 11, 10, 15, 30, utc),
            LastFullBackupInternal = new DateTime(2026, 12, 11, 10, 15, 30, utc),
            LocalBackup = new LocalBackup { BackupDirectory = "/tmp/backups", FileName = "x.ravendb-full-backup", TempFolderUsed = false, LastFullBackup = new DateTime(2026, 12, 11, 10, 15, 30, utc), FullBackupDurationInMs = 12 },
            UploadToS3 = new UploadToS3 { Skipped = true },
            LastEtag = 4,
            LastRaftIndex = new LastRaftIndex { LastEtag = 7, LastFullBackupEtag = 7 },
            FolderName = "2026-12-11-10-15-30",
            DurationInMs = 100,
            Version = 3,
            Error = new Error { Exception = "boom", At = new DateTime(2026, 12, 11, 10, 15, 31, utc) },
            LastOperationId = 9,
            LastDatabaseChangeVector = "A:4-x",
            IsEncrypted = false,
        };
        fx.Dynamic("periodic_backup_status", status.ToJson());
        fx.Dynamic("upload_progress", new UploadProgress().ToJson());
    }
}
