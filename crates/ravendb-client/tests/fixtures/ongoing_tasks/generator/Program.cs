// Generates the request and DTO fixtures of the ongoing-task areas (Phase 7) from
// RavenDB.Client (the version in OngoingTasksFixtureGen.csproj). Each area is a static class
// in its own file; it records C# commands (method, URL, headers, body, properties) under
// "requests" and C# JSON under "json", and the result is written to <area>.json.
//
//   dotnet run -- <output directory> [area ...]     (.NET 8 SDK or later)
//
// writes ../<area>.json for the named areas (every area when none is named). Regenerate when
// the upstream pin moves.

var outDir = args.Length > 0 ? args[0] : "out";
var only = args.Skip(1).ToHashSet();
Directory.CreateDirectory(outDir);

var areas = new (string Name, Func<Fixtures, Task> Run)[]
{
    ("backups", Backups.Run),
    ("connection_strings", async fx => { await ConnectionStrings.Run(fx); await Etl72.RunConnectionStrings(fx); }),
    ("etl", async fx => { await Etl.Run(fx); await Etl72.RunEtl(fx); }),
    ("ai", Ai.Run),
    ("cdc_sink", CdcSink.Run),
    ("ongoing_tasks", OngoingTasks.Run),
    ("queue_sink", QueueSink.Run),
    ("replication", Replication.Run),
};

foreach (var (name, run) in areas)
{
    if (only.Count > 0 && only.Contains(name) == false)
        continue;
    var fx = new Fixtures();
    await run(fx);
    fx.Write(Path.Combine(outDir, name + ".json"));
    Console.WriteLine($"{name}: {fx.Count} cases");
}
