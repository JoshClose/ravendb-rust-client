using System.Globalization;
using System.IO.Compression;
using System.Net;
using System.Xml.Linq;

namespace ApiExtractor;

/// <summary>A target framework moniker, reduced to what package asset selection needs.</summary>
sealed record Tfm(string Family, Version Version)
{
    public const string NetCore = "netcore";
    public const string NetStandard = "netstandard";
    public const string NetFramework = "netfx";

    /// <summary>
    /// Parses folder names (<c>net10.0</c>, <c>netstandard2.0</c>, <c>net461</c>) and nuspec group
    /// names (<c>.NETStandard2.0</c>, <c>.NETCoreApp3.1</c>, <c>.NETFramework4.6.1</c>). Returns null
    /// for monikers we can't use: platform-specific (<c>net8.0-windows</c>), portable profiles,
    /// Xamarin and so on.
    /// </summary>
    public static Tfm? Parse(string raw)
    {
        var s = raw.Trim().ToLowerInvariant().TrimStart('.');
        if (s.Contains('-') || s.Contains('+'))
        {
            return null;
        }

        if (s.StartsWith("netstandard", StringComparison.Ordinal))
        {
            return Make(NetStandard, s["netstandard".Length..]);
        }
        if (s.StartsWith("netcoreapp", StringComparison.Ordinal))
        {
            return Make(NetCore, s["netcoreapp".Length..]);
        }
        if (s.StartsWith("netframework", StringComparison.Ordinal))
        {
            return Make(NetFramework, s["netframework".Length..]);
        }
        if (s.StartsWith("net", StringComparison.Ordinal))
        {
            var rest = s[3..];
            if (rest.Contains('.'))
            {
                var t = Make(NetCore, rest);
                return t is { Version.Major: >= 5 } ? t : t is null ? null : t with { Family = NetFramework };
            }
            // net461, net48, net45: one digit per version component.
            if (rest.Length is >= 2 and <= 3 && rest.All(char.IsAsciiDigit))
            {
                return Make(NetFramework, string.Join('.', rest.ToCharArray()));
            }
        }
        return null;
    }

    static Tfm? Make(string family, string version)
    {
        if (!Version.TryParse(version.Contains('.') ? version : version + ".0", out var v))
        {
            return null;
        }
        return new Tfm(family, v);
    }

    /// <summary>
    /// How well assets built for <paramref name="raw"/> suit <paramref name="target"/>: higher is
    /// better, negative means unusable. An empty moniker (a nuspec group without
    /// <c>targetFramework</c>, or DLLs directly under <c>lib/</c>) suits anything, as a last resort.
    /// </summary>
    public static int Score(string? raw, Tfm target)
    {
        if (string.IsNullOrEmpty(raw))
        {
            return 1;
        }
        var c = Parse(raw);
        if (c is null)
        {
            return -1;
        }
        var v = c.Version.Major * 10_000 + Math.Max(c.Version.Minor, 0) * 100 + Math.Max(c.Version.Build, 0);
        return (target.Family, c.Family) switch
        {
            (NetCore, NetCore) when c.Version <= target.Version => 3_000_000 + v,
            (NetCore, NetStandard) when c.Version <= new Version(2, 1) => 2_000_000 + v,
            // .NET can't run these, but their metadata is good enough to resolve type names.
            (NetCore, NetFramework) => 1_000_000 + v,
            (NetStandard, NetStandard) when c.Version <= target.Version => 2_000_000 + v,
            _ => -1,
        };
    }
}

/// <summary>The DLLs of one <c>lib/&lt;tfm&gt;/</c> folder of a package.</summary>
sealed record LibFolder(string Tfm, SortedDictionary<string, byte[]> Files);

/// <summary>A resolved dependency package.</summary>
sealed record ResolvedPackage(string Id, string Version, LibFolder? Lib);

/// <summary>Downloads NuGet packages from nuget.org into a local cache and reads their assets.</summary>
sealed class PackageCache(string cacheDir)
{
    static readonly HttpClient Http = CreateClient();

    static HttpClient CreateClient()
    {
        var client = new HttpClient { Timeout = TimeSpan.FromMinutes(5) };
        client.DefaultRequestHeaders.UserAgent.ParseAdd("api-extractor/1.0");
        return client;
    }

    /// <summary>Returns the path of the cached <c>.nupkg</c>, downloading it first if needed.</summary>
    public async Task<string> GetAsync(string id, string version)
    {
        var lid = id.ToLowerInvariant();
        var lv = NormalizeVersion(version);
        var path = Path.Combine(cacheDir, $"{lid}.{lv}.nupkg");
        if (File.Exists(path))
        {
            return path;
        }

        Directory.CreateDirectory(cacheDir);
        var url = $"https://api.nuget.org/v3-flatcontainer/{lid}/{lv}/{lid}.{lv}.nupkg";
        Program.Log($"downloading {url}");
        var tmp = path + ".part";
        for (var attempt = 1; ; attempt++)
        {
            try
            {
                using var response = await Http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead);
                if (response.StatusCode == HttpStatusCode.NotFound)
                {
                    throw new InvalidOperationException($"{id} {version} does not exist on nuget.org ({url})");
                }
                response.EnsureSuccessStatusCode();
                await using (var file = File.Create(tmp))
                {
                    await response.Content.CopyToAsync(file);
                }
                // Fail now, not later, if the download is truncated.
                using (ZipFile.OpenRead(tmp))
                {
                }
                File.Move(tmp, path, overwrite: true);
                return path;
            }
            catch (Exception e) when (attempt < 3 && e is HttpRequestException or IOException or InvalidDataException or TaskCanceledException)
            {
                Program.Log($"  attempt {attempt} failed ({e.Message}); retrying");
                await Task.Delay(TimeSpan.FromSeconds(2 * attempt));
            }
        }
    }

    /// <summary>
    /// Picks the <c>lib/&lt;tfm&gt;/</c> folder that suits <paramref name="target"/> best, optionally
    /// only among folders that contain <paramref name="mustContain"/>, and reads its DLLs.
    /// </summary>
    public static LibFolder? SelectLib(ZipArchive zip, Tfm target, string? mustContain = null)
    {
        var folders = new SortedDictionary<string, List<ZipArchiveEntry>>(StringComparer.OrdinalIgnoreCase);
        foreach (var entry in zip.Entries)
        {
            var parts = entry.FullName.Split('/');
            if (!parts[0].Equals("lib", StringComparison.OrdinalIgnoreCase)
                || !parts[^1].EndsWith(".dll", StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }
            var folder = parts.Length switch
            {
                2 => "",
                3 => parts[1],
                _ => null,
            };
            if (folder is null)
            {
                continue;
            }
            if (!folders.TryGetValue(folder, out var list))
            {
                folders[folder] = list = [];
            }
            list.Add(entry);
        }

        var best = folders
            .Where(f => mustContain is null || f.Value.Any(e => e.Name.Equals(mustContain, StringComparison.OrdinalIgnoreCase)))
            .Select(f => (Folder: f, Score: Tfm.Score(f.Key, target)))
            .Where(f => f.Score >= 0)
            .OrderByDescending(f => f.Score)
            .ThenBy(f => f.Folder.Key, StringComparer.Ordinal)
            .Select(f => f.Folder)
            .FirstOrDefault();
        if (best.Value is null)
        {
            return null;
        }

        var files = new SortedDictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);
        foreach (var entry in best.Value)
        {
            using var stream = entry.Open();
            using var buffer = new MemoryStream();
            stream.CopyTo(buffer);
            files[entry.Name] = buffer.ToArray();
        }
        return new LibFolder(best.Key, files);
    }

    /// <summary>The package's direct dependencies for <paramref name="target"/>, from its nuspec.</summary>
    public static List<(string Id, string Version)> ReadDependencies(ZipArchive zip, Tfm target)
    {
        var nuspec = zip.Entries.FirstOrDefault(e =>
            !e.FullName.Contains('/') && e.FullName.EndsWith(".nuspec", StringComparison.OrdinalIgnoreCase));
        if (nuspec is null)
        {
            return [];
        }

        XDocument doc;
        using (var stream = nuspec.Open())
        {
            doc = XDocument.Load(stream);
        }
        var dependencies = doc.Descendants().FirstOrDefault(e => e.Name.LocalName == "dependencies");
        if (dependencies is null)
        {
            return [];
        }

        var groups = dependencies.Elements().Where(e => e.Name.LocalName == "group").ToList();
        IEnumerable<XElement> chosen;
        if (groups.Count == 0)
        {
            chosen = dependencies.Elements();
        }
        else
        {
            var best = groups
                .Select(g => (Group: g, Score: Tfm.Score(g.Attribute("targetFramework")?.Value, target)))
                .Where(g => g.Score >= 0)
                .OrderByDescending(g => g.Score)
                .Select(g => g.Group)
                .FirstOrDefault();
            chosen = best?.Elements() ?? [];
        }

        var result = new List<(string, string)>();
        foreach (var d in chosen.Where(e => e.Name.LocalName == "dependency"))
        {
            var id = d.Attribute("id")?.Value;
            var version = LowerBound(d.Attribute("version")?.Value);
            if (id is not null && version is not null)
            {
                result.Add((id, version));
            }
        }
        return result;
    }

    /// <summary>
    /// Resolves the dependency closure of <paramref name="root"/> for <paramref name="target"/>
    /// breadth-first (nearest version wins, as in NuGet). Packages the .NET runtime already provides
    /// are skipped. A package that can't be downloaded is reported and skipped.
    /// </summary>
    public async Task<List<ResolvedPackage>> ResolveDependenciesAsync(
        ZipArchive root, Tfm target, Func<string, bool> providedByRuntime, Diagnostics diag)
    {
        var resolved = new List<ResolvedPackage>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var queue = new Queue<(string Id, string Version)>(ReadDependencies(root, target));
        while (queue.Count > 0)
        {
            var (id, version) = queue.Dequeue();
            if (!seen.Add(id) || IsPlatformPackage(id) || providedByRuntime(id))
            {
                continue;
            }

            string path;
            try
            {
                path = await GetAsync(id, version);
            }
            catch (Exception e) when (e is HttpRequestException or IOException or InvalidOperationException or InvalidDataException or TaskCanceledException)
            {
                diag.Degrade($"cannot download dependency {id} {version}: {e.Message}");
                continue;
            }

            using var zip = ZipFile.OpenRead(path);
            resolved.Add(new ResolvedPackage(id, NormalizeVersion(version), SelectLib(zip, target)));
            foreach (var dependency in ReadDependencies(zip, target))
            {
                queue.Enqueue(dependency);
            }
        }
        resolved.Sort((a, b) => StringComparer.OrdinalIgnoreCase.Compare(a.Id, b.Id));
        return resolved;
    }

    static bool IsPlatformPackage(string id) =>
        id.Equals("NETStandard.Library", StringComparison.OrdinalIgnoreCase)
        || id.StartsWith("Microsoft.NETCore.", StringComparison.OrdinalIgnoreCase)
        || id.StartsWith("runtime.", StringComparison.OrdinalIgnoreCase);

    /// <summary>The lowest version a NuGet version range allows (what NuGet itself picks).</summary>
    public static string? LowerBound(string? range)
    {
        if (string.IsNullOrWhiteSpace(range))
        {
            return null;
        }
        var s = range.Trim();
        if (s[0] is '[' or '(')
        {
            s = s[1..];
            var end = s.IndexOfAny([',', ']', ')']);
            s = (end >= 0 ? s[..end] : s).Trim();
            if (s.Length == 0)
            {
                return null;
            }
        }
        return NormalizeVersion(s);
    }

    /// <summary>NuGet's normalized version string, as used in flat-container URLs.</summary>
    public static string NormalizeVersion(string version)
    {
        var v = version.Trim();
        var plus = v.IndexOf('+');
        if (plus >= 0)
        {
            v = v[..plus];
        }
        string? prerelease = null;
        var dash = v.IndexOf('-');
        if (dash >= 0)
        {
            prerelease = v[(dash + 1)..];
            v = v[..dash];
        }
        var parts = v.Split('.')
            .Select(p => long.TryParse(p, NumberStyles.None, CultureInfo.InvariantCulture, out var n)
                ? n.ToString(CultureInfo.InvariantCulture)
                : p)
            .ToList();
        while (parts.Count < 3)
        {
            parts.Add("0");
        }
        if (parts.Count == 4 && parts[3] == "0")
        {
            parts.RemoveAt(3);
        }
        var result = string.Join('.', parts);
        if (prerelease is not null)
        {
            result += "-" + prerelease;
        }
        return result.ToLowerInvariant();
    }
}
