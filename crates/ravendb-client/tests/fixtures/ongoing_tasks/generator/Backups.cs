using Raven.Client.Documents.Operations.Backups;

public static class Backups
{
    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;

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

        await Task.CompletedTask;
    }
}
