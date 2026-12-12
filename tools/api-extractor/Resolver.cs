using System.Reflection;

namespace ApiExtractor;

/// <summary>
/// Resolves assembly references for the <see cref="MetadataLoadContext"/> by simple name. The first
/// source registered for a name wins, so register the package's own DLLs first, then the runtime,
/// then dependency packages.
/// </summary>
sealed class Resolver : MetadataAssemblyResolver
{
    readonly Dictionary<string, Func<MetadataLoadContext, Assembly>> _sources = new(StringComparer.OrdinalIgnoreCase);
    readonly Dictionary<string, Assembly> _loaded = new(StringComparer.OrdinalIgnoreCase);

    /// <summary>References that no source could satisfy, as <c>Name, Version=x.y.z.w</c>.</summary>
    public SortedSet<string> Unresolved { get; } = new(StringComparer.Ordinal);

    public void AddBytes(string fileName, byte[] bytes) =>
        _sources.TryAdd(Path.GetFileNameWithoutExtension(fileName), ctx => ctx.LoadFromByteArray(bytes));

    public void AddFile(string path) =>
        _sources.TryAdd(Path.GetFileNameWithoutExtension(path), ctx => ctx.LoadFromAssemblyPath(path));

    public override Assembly? Resolve(MetadataLoadContext context, AssemblyName assemblyName)
    {
        var name = assemblyName.Name;
        if (name is null)
        {
            return null;
        }
        if (_loaded.TryGetValue(name, out var assembly))
        {
            return assembly;
        }
        if (!_sources.TryGetValue(name, out var load))
        {
            Unresolved.Add($"{name}, Version={assemblyName.Version}");
            return null;
        }
        assembly = load(context);
        _loaded[name] = assembly;
        return assembly;
    }
}

/// <summary>Warnings collected during extraction. Everything here ends up in the snapshot.</summary>
sealed class Diagnostics
{
    /// <summary>How many places in the output are less precise than they should be.</summary>
    public int Degraded { get; private set; }

    /// <summary>Distinct warning messages with how often each occurred (printed, not serialized).</summary>
    public SortedDictionary<string, int> Messages { get; } = new(StringComparer.Ordinal);

    public void Degrade(string message)
    {
        Degraded++;
        Messages[message] = Messages.GetValueOrDefault(message) + 1;
    }
}
