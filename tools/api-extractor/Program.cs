using System.Collections.Immutable;
using System.IO.Compression;
using System.Reflection;
using System.Reflection.Metadata;
using System.Reflection.PortableExecutable;
using System.Text.Json.Nodes;

namespace ApiExtractor;

static class Program
{
    const string Usage = """
        Usage: api-extractor <version> --output <file> [options]

        Downloads a NuGet package (cached under --cache-dir), reflects over the public API of its
        main assembly and writes a normalized, deterministic JSON snapshot to <file>.

        Options:
          --output <file>       Where to write the snapshot (required).
          --cache-dir <dir>     NuGet package cache (default: .upstream/nuget).
          --package <id>        Package id (default: RavenDB.Client).
          --assembly <name>     Assembly to dump, without .dll (default: Raven.Client).
          --no-deps             Don't resolve dependency packages (tests graceful degradation).
          --list-attributes     Print the attribute types used on the public API to stderr.
        """;

    sealed class Options
    {
        public string? Version;
        public string? Output;
        public string CacheDir = Path.Combine(".upstream", "nuget");
        public string Package = "RavenDB.Client";
        public string Assembly = "Raven.Client";
        public bool NoDeps;
        public bool ListAttributes;
        public bool Help;

        public static Options Parse(string[] args)
        {
            var o = new Options();
            for (var i = 0; i < args.Length; i++)
            {
                string Value() => i + 1 < args.Length ? args[++i] : throw new ArgumentException($"{args[i]} needs a value");
                switch (args[i])
                {
                    case "--output" or "-o":
                        o.Output = Value();
                        break;
                    case "--cache-dir":
                        o.CacheDir = Value();
                        break;
                    case "--package":
                        o.Package = Value();
                        break;
                    case "--assembly":
                        o.Assembly = Value();
                        break;
                    case "--no-deps":
                        o.NoDeps = true;
                        break;
                    case "--list-attributes":
                        o.ListAttributes = true;
                        break;
                    case "--help" or "-h":
                        o.Help = true;
                        break;
                    case var a when a.StartsWith('-'):
                        throw new ArgumentException($"unknown option {a}");
                    case var a when o.Version is null:
                        o.Version = a;
                        break;
                    default:
                        throw new ArgumentException($"unexpected argument {args[i]}");
                }
            }
            if (!o.Help && (o.Version is null || o.Output is null))
            {
                throw new ArgumentException("a version and --output are required");
            }
            return o;
        }
    }

    public static void Log(string message) => Console.Error.WriteLine(message);

    static async Task<int> Main(string[] args)
    {
        Options options;
        try
        {
            options = Options.Parse(args);
        }
        catch (ArgumentException e)
        {
            Log($"error: {e.Message}\n\n{Usage}");
            return 2;
        }
        if (options.Help)
        {
            Console.WriteLine(Usage);
            return 0;
        }

        try
        {
            await Run(options);
            return 0;
        }
        catch (Exception e)
        {
            Log($"error: {e.Message}");
            return 1;
        }
    }

    static async Task Run(Options options)
    {
        var version = options.Version!;
        var diag = new Diagnostics();
        var cache = new PackageCache(options.CacheDir);

        // The runtime we run on is the newest framework we can resolve references against.
        var runtime = new Tfm(Tfm.NetCore, new Version(Environment.Version.Major, Environment.Version.Minor));
        var runtimeDir = Path.GetDirectoryName(typeof(object).Assembly.Location)!;
        var dllName = options.Assembly + ".dll";

        var nupkg = await cache.GetAsync(options.Package, version);
        using var zip = ZipFile.OpenRead(nupkg);
        var lib = PackageCache.SelectLib(zip, runtime, dllName)
            ?? throw new InvalidOperationException($"{options.Package} {version} has no lib/ folder with {dllName} usable from {runtime}");
        var tfm = Tfm.Parse(lib.Tfm) ?? runtime;
        Log($"{options.Package} {version}: using lib/{lib.Tfm}/ ({string.Join(", ", lib.Files.Keys)})");

        var dependencies = options.NoDeps
            ? []
            : await cache.ResolveDependenciesAsync(zip, tfm, id => File.Exists(Path.Combine(runtimeDir, id + ".dll")), diag);
        foreach (var dependency in dependencies)
        {
            Log($"  dependency {dependency.Id} {dependency.Version}: "
                + (dependency.Lib is { } l ? $"lib/{l.Tfm}/ ({string.Join(", ", l.Files.Keys)})" : "no usable lib/ folder"));
        }

        var resolver = new Resolver();
        foreach (var (file, bytes) in lib.Files)
        {
            resolver.AddBytes(file, bytes);
        }
        foreach (var path in Directory.EnumerateFiles(runtimeDir, "*.dll").Order(StringComparer.OrdinalIgnoreCase))
        {
            resolver.AddFile(path);
        }
        foreach (var (file, bytes) in dependencies.Where(d => d.Lib is not null).SelectMany(d => d.Lib!.Files))
        {
            resolver.AddBytes(file, bytes);
        }

        using var mlc = new MetadataLoadContext(resolver, "System.Private.CoreLib");
        var assembly = mlc.LoadFromAssemblyName(options.Assembly);
        using var pe = new PEReader(ImmutableArray.Create(lib.Files[dllName]));
        var md = pe.GetMetadataReader();

        // Every reference of every shipped DLL should resolve; report the ones that don't.
        foreach (var bytes in lib.Files.Values)
        {
            using var filePe = new PEReader(ImmutableArray.Create(bytes));
            if (!filePe.HasMetadata)
            {
                continue;
            }
            var reader = filePe.GetMetadataReader();
            foreach (var handle in reader.AssemblyReferences)
            {
                var name = reader.GetAssemblyReference(handle).GetAssemblyName();
                try
                {
                    mlc.LoadFromAssemblyName(name);
                }
                catch (FileNotFoundException)
                {
                    // Recorded by the resolver.
                }
            }
        }

        var extractor = new Extractor(mlc, assembly, md, diag, options.ListAttributes);
        var types = extractor.ExtractTypes();

        var root = new JsonObject
        {
            ["format"] = 1,
            ["package"] = new JsonObject
            {
                ["id"] = options.Package,
                ["version"] = version,
                ["target_framework"] = lib.Tfm,
                ["files"] = new JsonArray([.. lib.Files.Keys.Select(f => (JsonNode)f)]),
            },
            ["assembly"] = AssemblyInfo(assembly, md),
            ["dependencies"] = new JsonArray([.. dependencies.Select(d => (JsonNode)new JsonObject
            {
                ["id"] = d.Id,
                ["version"] = d.Version,
                ["target_framework"] = d.Lib?.Tfm,
            })]),
            ["warnings"] = new JsonObject
            {
                ["unresolved_assemblies"] = new JsonArray([.. resolver.Unresolved.Select(u => (JsonNode)u)]),
                ["degraded"] = diag.Degraded,
            },
            ["types"] = types,
        };
        JsonOut.WriteFile(options.Output!, root, types);

        foreach (var (message, count) in diag.Messages)
        {
            Log($"warning: {message}{(count > 1 ? $" (x{count})" : "")}");
        }
        foreach (var unresolved in resolver.Unresolved)
        {
            Log($"warning: unresolved reference {unresolved}");
        }
        if (options.ListAttributes)
        {
            foreach (var (name, count) in extractor.AttributeCensus.OrderByDescending(kv => kv.Value).ThenBy(kv => kv.Key, StringComparer.Ordinal))
            {
                Log($"{count,8}  {name}");
            }
        }
        Log($"wrote {options.Output}: {extractor.TypeCount} types, {extractor.MemberCount} members, "
            + $"{resolver.Unresolved.Count} unresolved references, {diag.Degraded} degraded entries");
    }

    static JsonObject AssemblyInfo(Assembly assembly, MetadataReader md)
    {
        var name = assembly.GetName();
        var o = new JsonObject
        {
            ["name"] = name.Name,
            ["version"] = name.Version?.ToString(),
        };
        var token = name.GetPublicKeyToken();
        if (token is { Length: > 0 })
        {
            o["public_key_token"] = Convert.ToHexStringLower(token);
        }
        var versions = new SortedDictionary<string, string>(StringComparer.Ordinal);
        foreach (var handle in md.GetAssemblyDefinition().GetCustomAttributes())
        {
            var attribute = md.GetCustomAttribute(handle);
            if (attribute.Constructor.Kind != HandleKind.MemberReference)
            {
                continue;
            }
            var parent = md.GetMemberReference((MemberReferenceHandle)attribute.Constructor).Parent;
            if (parent.Kind != HandleKind.TypeReference)
            {
                continue;
            }
            var key = md.GetString(md.GetTypeReference((TypeReferenceHandle)parent).Name) switch
            {
                "AssemblyFileVersionAttribute" => "file_version",
                "AssemblyInformationalVersionAttribute" => "informational_version",
                _ => null,
            };
            if (key is null)
            {
                continue;
            }
            // Both attributes take a single string: blob = prolog (2 bytes), then a SerString.
            var blob = md.GetBlobReader(attribute.Value);
            blob.ReadUInt16();
            if (blob.ReadSerializedString() is { } value)
            {
                versions[key] = value;
            }
        }
        foreach (var (key, value) in versions)
        {
            o[key] = value;
        }

        var references = md.AssemblyReferences
            .Select(h => md.GetAssemblyReference(h))
            .Select(r => $"{md.GetString(r.Name)}, Version={r.Version}")
            .Order(StringComparer.Ordinal);
        o["references"] = new JsonArray([.. references.Select(r => (JsonNode)r)]);
        return o;
    }
}
