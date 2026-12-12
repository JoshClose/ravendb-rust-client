using Raven.Client.Documents.Operations.OngoingTasks;

public static class OngoingTasks
{
    public static async Task Run(Fixtures fx)
    {
        var c = fx.Conventions;
        var ctx = fx.Ctx;
        await fx.Case("delete_ongoing_task", () => new DeleteOngoingTaskOperation(5, OngoingTaskType.ElasticSearchEtl).GetCommand(c, ctx));
        await fx.Case("toggle_ongoing_task_disable", () => new ToggleOngoingTaskStateOperation(5, OngoingTaskType.Backup, true).GetCommand(c, ctx));
        await fx.Case("toggle_ongoing_task_enable", () => new ToggleOngoingTaskStateOperation(7, OngoingTaskType.QueueSink, false).GetCommand(c, ctx));
        await fx.Case("toggle_ongoing_task_by_name", () => ((ToggleOngoingTaskStateOperation)Fixtures.Construct(
            typeof(ToggleOngoingTaskStateOperation).FullName, "my task/ü", OngoingTaskType.RavenEtl, true)).GetCommand(c, ctx));
        await fx.Case("toggle_ongoing_task_by_blank_name", () => ((ToggleOngoingTaskStateOperation)Fixtures.Construct(
            typeof(ToggleOngoingTaskStateOperation).FullName, "  ", OngoingTaskType.RavenEtl, true)).GetCommand(c, ctx));
        await fx.Case("get_ongoing_task_info_by_id", () => new GetOngoingTaskInfoOperation(5, OngoingTaskType.Backup).GetCommand(c, ctx));
        await fx.Case("get_ongoing_task_info_by_name", () => new GetOngoingTaskInfoOperation("my task/ü", OngoingTaskType.QueueEtl).GetCommand(c, ctx));
        await fx.Case("get_ongoing_task_info_hub_by_name", () => new GetOngoingTaskInfoOperation("hub", OngoingTaskType.PullReplicationAsHub).GetCommand(c, ctx));
        await fx.Case("get_ongoing_task_info_hub_by_id", () => new GetOngoingTaskInfoOperation(5, OngoingTaskType.PullReplicationAsHub).GetCommand(c, ctx));
        await fx.Case("get_ongoing_task_info_blank_name", () => new GetOngoingTaskInfoOperation(" ", OngoingTaskType.Backup).GetCommand(c, ctx));
        await fx.Case("get_pull_replication_tasks_info", () => new GetPullReplicationTasksInfoOperation(12).GetCommand(c, ctx));
    }
}
