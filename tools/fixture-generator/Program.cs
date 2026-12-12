// Generates the expected values that ravendb-client's unit tests compare against, by running the
// real RavenDB.Client code over inputs (ADR-0004, "Validation"). Run it from the repository root
// whenever the inputs change or the pin moves to a new RavenDB.Client release:
//
//   dotnet run --project tools/fixture-generator -- crates/ravendb-client/tests/fixtures
//
// Reads (relative to the fixtures directory):
//   exceptions/bodies/<name>.<status>.json     error bodies captured from a RavenDB 6.2.24 server
//   exceptions/synthetic/<name>.<status>.json  hand-written bodies for the dispatcher's edge cases
// and tools/fixture-generator/words.txt (plus the edge cases in ExtraWords below).
//
// Writes:
//   conventions/inflector.json           Inflector.Pluralize, Singularize and Capitalize per word
//   conventions/document_id_prefix.json  DocumentConventions.DefaultTransformCollectionNameToDocumentIdPrefix
//   conventions/collection_names.json    DocumentConventions.DefaultGetCollectionName for the types in
//                                        the Fixtures namespace below
//   conventions/hilo_commands.json       the URLs NextHiLoCommand and HiLoReturnCommand build
//   exceptions/expected.json             what ExceptionDispatcher.Throw (a failed command) and
//                                        RequestExecutor.ReadExceptionFromServer (a failed node) make
//                                        of each body
//   exceptions/corelib_exception_types.json  the System.Private.CoreLib exception types that
//                                        ExceptionDispatcher can resolve by name and create with a
//                                        message (it wraps those in a RavenException)
//
// Internal members (Inflector, ExceptionDispatcher, ReadExceptionFromServer) are reached by
// reflection. Everything runs under the invariant culture. Environment.NewLine, which the client
// puts into some messages, is written as "\n" (the Rust port uses "\n" on every platform).

using System.Globalization;
using System.Net;
using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using Raven.Client.Documents.Commands;
using Raven.Client.Documents.Conventions;
using Raven.Client.Http;
using Sparrow.Json;

namespace FixtureGenerator;

static class Program
{
    static readonly Assembly Client = typeof(DocumentConventions).Assembly;

    static readonly JsonSerializerOptions Output = new()
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
        Converters = { new JsonStringEnumConverter() },
    };

    // Words that are awkward to keep in a text file: empty, whitespace and characters whose case
    // folding differs between engines.
    static readonly string[] ExtraWords =
    [
        "",
        " ",
        "Kelvin",   // KELVIN SIGN, which case-folds to k
        "Key",
        "Buſ",      // LATIN SMALL LETTER LONG S, which case-folds to s
        "Houſe",
        "İndex",    // LATIN CAPITAL LETTER I WITH DOT ABOVE
        "Matrİx",
        "Quİz",
        "İnformation",
        "𝐀ser", // MATHEMATICAL BOLD CAPITAL A, outside the BMP
        "AB𝐀",
        "ǅungla",   // a titlecase letter
        "ⅣBox",     // ROMAN NUMERAL FOUR (Other_Uppercase, not Lu)
        "ⒶⒷc", // CIRCLED LATIN CAPITAL LETTERS (Other_Uppercase, not Lu)
        "user\t",
        "\u0131x",      // LATIN SMALL LETTER DOTLESS I
        "\u017Fx",
        "\u00DFx",      // LATIN SMALL LETTER SHARP S, whose full uppercase is two letters
        "\u0149x",      // LATIN SMALL LETTER N PRECEDED BY APOSTROPHE, likewise
        "\u1FB3x",      // GREEK SMALL LETTER ALPHA WITH YPOGEGRAMMENI, likewise
        "\uD801\uDC00bc",        // DESERET CAPITAL LETTER LONG I, outside the BMP
        "\uD801\uDC00\uD801\uDC01c",
        "\uD801\uDC28bc",        // DESERET SMALL LETTER LONG I
        "\u00B5x",      // MICRO SIGN, whose uppercase is GREEK CAPITAL LETTER MU
        "\u1F80x",      // GREEK SMALL LETTER ALPHA WITH PSILI AND YPOGEGRAMMENI
        "\u1F88x",      // its titlecase form, which has no simple uppercase
        "\u1FF3x",      // GREEK SMALL LETTER OMEGA WITH YPOGEGRAMMENI
        "\u01C9x",      // LATIN SMALL LETTER LJ
        "\u01F0x",      // LATIN SMALL LETTER J WITH CARON, whose full uppercase is two letters
        "\u0390x",      // GREEK SMALL LETTER IOTA WITH DIALYTIKA AND TONOS, likewise
        "\uFB00x",      // LATIN SMALL LIGATURE FF, likewise
        "\u0345x",      // COMBINING GREEK YPOGEGRAMMENI, whose uppercase is a capital iota
        "x\u1E9E\u03A3\u0130", // CAPITAL SHARP S, CAPITAL SIGMA and capital dotted I, lowered
        "\u0130\u0130",          // two capitals that stay as they are when lowered
        "Ab\u212A",              // KELVIN SIGN, which lowers to k
        "\u00D0\u00DE",         // ETH and THORN
        "\u10A0\u10A1",         // GEORGIAN CAPITAL LETTERS AN and BAN
        "\u13A0\u13A1",         // CHEROKEE LETTERS A and E
        "\uA7C5\uA7C6",         // LATIN CAPITAL LETTERS S WITH HOOK and Z WITH PALATAL HOOK
    ];

    static int Main(string[] args)
    {
        if (args.Length != 1)
        {
            Console.Error.WriteLine("Usage: fixture-generator <fixtures-dir>");
            return 2;
        }

        CultureInfo.DefaultThreadCurrentCulture = CultureInfo.InvariantCulture;
        CultureInfo.DefaultThreadCurrentUICulture = CultureInfo.InvariantCulture;
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        CultureInfo.CurrentUICulture = CultureInfo.InvariantCulture;

        var fixtures = args[0];
        var words = ReadWords();

        Write(Path.Combine(fixtures, "conventions", "inflector.json"), Inflector(words));
        Write(Path.Combine(fixtures, "conventions", "document_id_prefix.json"), DocumentIdPrefixes(words));
        Write(Path.Combine(fixtures, "conventions", "collection_names.json"), CollectionNames());
        Write(Path.Combine(fixtures, "conventions", "hilo_commands.json"), HiLoCommands());
        Write(Path.Combine(fixtures, "exceptions", "expected.json"), Exceptions(fixtures).GetAwaiter().GetResult());
        Write(Path.Combine(fixtures, "exceptions", "corelib_exception_types.json"), CoreLibExceptionTypes());
        return 0;
    }

    static List<string> ReadWords()
    {
        var file = Path.Combine(AppContext.BaseDirectory, "words.txt");
        var words = new List<string>();
        foreach (var line in File.ReadAllLines(file, Encoding.UTF8))
        {
            if (line.Length == 0)
                continue;
            words.Add(line);
        }
        words.AddRange(ExtraWords);
        return words.Distinct(StringComparer.Ordinal).ToList();
    }

    static void Write(string path, JsonNode node)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        var text = node.ToJsonString(Output).Replace("\r\n", "\n") + "\n";
        File.WriteAllText(path, text, new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));
        Console.WriteLine($"wrote {path}");
    }

    // ----- Conventions -----

    static JsonNode Inflector(List<string> words)
    {
        var inflector = Client.GetType("Raven.Client.Documents.Conventions.Inflector", throwOnError: true)!;
        var pluralize = inflector.GetMethod("Pluralize", BindingFlags.Public | BindingFlags.Static)!;
        var singularize = inflector.GetMethod("Singularize", BindingFlags.Public | BindingFlags.Static)!;
        var capitalize = inflector.GetMethod("Capitalize", BindingFlags.Public | BindingFlags.Static)!;

        var result = new JsonArray();
        foreach (var word in words)
        {
            result.Add(new JsonObject
            {
                ["word"] = word,
                ["plural"] = Call(pluralize, word),
                ["singular"] = Call(singularize, word),
                ["capitalized"] = Call(capitalize, word),
            });
        }
        return result;

        // null when the method returns null or throws (Capitalize("") throws).
        static string? Call(MethodInfo method, string word)
        {
            try
            {
                return (string?)method.Invoke(null, [word]);
            }
            catch (TargetInvocationException)
            {
                return null;
            }
        }
    }

    static JsonNode DocumentIdPrefixes(List<string> words)
    {
        var pluralize = Client.GetType("Raven.Client.Documents.Conventions.Inflector", throwOnError: true)!
            .GetMethod("Pluralize", BindingFlags.Public | BindingFlags.Static)!;
        var names = new List<string>();
        foreach (var word in words)
        {
            names.Add(word);
            names.Add((string)pluralize.Invoke(null, [word])!);
        }

        var result = new JsonArray();
        foreach (var name in names.Distinct(StringComparer.Ordinal))
        {
            result.Add(new JsonObject
            {
                ["collection"] = name,
                ["prefix"] = DocumentConventions.DefaultTransformCollectionNameToDocumentIdPrefix(name),
            });
        }
        return result;
    }

    static JsonNode CollectionNames()
    {
        // The Rust test declares types with the same names and shapes.
        (string Name, Type Type)[] types =
        [
            ("User", typeof(Fixtures.User)),
            ("Person", typeof(Fixtures.Person)),
            ("Category", typeof(Fixtures.Category)),
            ("Child", typeof(Fixtures.Child)),
            ("Mouse", typeof(Fixtures.Mouse)),
            ("Status", typeof(Fixtures.Status)),
            ("Matrix", typeof(Fixtures.Matrix)),
            ("OrderLine", typeof(Fixtures.OrderLine)),
            ("Box<User>", typeof(Fixtures.Box<Fixtures.User>)),
            ("Box<Box<Category>>", typeof(Fixtures.Box<Fixtures.Box<Fixtures.Category>>)),
            ("Pair<User, Person>", typeof(Fixtures.Pair<Fixtures.User, Fixtures.Person>)),
            ("Pair<Box<Child>, Mouse>", typeof(Fixtures.Pair<Fixtures.Box<Fixtures.Child>, Fixtures.Mouse>)),
            ("Outer.Inner", typeof(Fixtures.Outer.Inner)),
            ("object", typeof(object)),
            ("anonymous", new { Name = "x" }.GetType()),
            ("interface", typeof(Fixtures.IShape)),
            ("abstract", typeof(Fixtures.Shape)),
        ];

        var result = new JsonArray();
        foreach (var (name, type) in types)
        {
            var entry = new JsonObject { ["type"] = name };
            try
            {
                entry["collection"] = DocumentConventions.DefaultGetCollectionName(type);
            }
            catch (Exception e)
            {
                entry["error"] = $"{e.GetType().FullName}: {e.Message}";
            }
            result.Add(entry);
        }
        return result;
    }

    static JsonNode HiLoCommands()
    {
        var node = new ServerNode { Url = "http://127.0.0.1:8080", Database = "db" };
        var utc = new DateTime(2026, 12, 11, 22, 23, 37, DateTimeKind.Utc).AddTicks(3928178);
        var unspecified = new DateTime(2026, 1, 2, 3, 4, 5, DateTimeKind.Unspecified).AddTicks(1);

        (string Tag, long LastBatchSize, DateTime? LastRangeAt, char Separator, long LastMax)[] next =
        [
            ("users", 0, DateTime.MinValue, '/', 0),
            ("users", 32, utc, '/', 32),
            ("Orders", 64, unspecified, '-', 96),
            ("order lines", 0, null, '/', 0),
            ("ünïcödé/tag", 0, null, '/', 0),
            ("a&b=c+d%e?f#g", 1, null, '+', 1),
            ("users", 0, null, ' ', 0),
            ("users", 0, null, '|', 0),
            ("users", 0, null, 'é', -1),
        ];
        (string Tag, long Last, long End)[] returns =
        [
            ("users", 40, 96),
            ("a&b c/d", 0, 32),
            ("ünï", 5, 5),
            ("users", -1, 5),
            ("users", 5, -1),
        ];

        var nextResults = new JsonArray();
        foreach (var c in next)
        {
            using var context = JsonOperationContext.ShortTermSingleUse();
            var command = new NextHiLoCommand(c.Tag, c.LastBatchSize, c.LastRangeAt, c.Separator, c.LastMax);
            var request = command.CreateRequest(context, node, out var url);
            nextResults.Add(new JsonObject
            {
                ["tag"] = c.Tag,
                ["last_batch_size"] = c.LastBatchSize,
                ["last_range_at"] = c.LastRangeAt switch
                {
                    null => null,
                    var d => new JsonObject
                    {
                        ["ticks"] = d.Value.Ticks,
                        ["utc"] = d.Value.Kind == DateTimeKind.Utc,
                    },
                },
                ["separator"] = c.Separator.ToString(),
                ["last_max"] = c.LastMax,
                ["method"] = request.Method.Method,
                ["url"] = url,
            });
        }

        var returnResults = new JsonArray();
        foreach (var c in returns)
        {
            var entry = new JsonObject { ["tag"] = c.Tag, ["last"] = c.Last, ["end"] = c.End };
            try
            {
                using var context = JsonOperationContext.ShortTermSingleUse();
                var command = new HiLoReturnCommand(c.Tag, c.Last, c.End);
                var request = command.CreateRequest(context, node, out var url);
                entry["method"] = request.Method.Method;
                entry["url"] = url;
            }
            catch (Exception e)
            {
                entry["error"] = $"{e.GetType().FullName}: {e.Message}";
            }
            returnResults.Add(entry);
        }

        return new JsonObject
        {
            ["node_url"] = node.Url,
            ["database"] = node.Database,
            ["next"] = nextResults,
            ["return"] = returnResults,
        };
    }

    // ----- Exceptions -----

    const string RequestUrl = "http://127.0.0.1:8080/databases/db/docs?id=users%2F1";

    static async Task<JsonNode> Exceptions(string fixtures)
    {
        var dispatcher = Client.GetType("Raven.Client.Exceptions.ExceptionDispatcher", throwOnError: true)!;
        var throwMethod = dispatcher.GetMethod("Throw", BindingFlags.Public | BindingFlags.Static)!;
        var behavior = Client.GetType("Raven.Client.Http.Behaviors.AbstractCommandResponseBehavior+CommandUnsuccessfulResponseBehavior", throwOnError: true)!;
        var wrapException = Enum.Parse(behavior, "WrapException");
        var readExceptionFromServer = typeof(RequestExecutor).GetMethod("ReadExceptionFromServer", BindingFlags.NonPublic | BindingFlags.Static)!;

        var cases = new JsonArray();
        foreach (var directory in new[] { "bodies", "synthetic" })
        {
            var files = Directory.GetFiles(Path.Combine(fixtures, "exceptions", directory), "*.json")
                .OrderBy(f => f, StringComparer.Ordinal);
            foreach (var file in files)
            {
                var fileName = Path.GetFileName(file);
                var parts = fileName.Split('.');
                var status = (HttpStatusCode)int.Parse(parts[^2], CultureInfo.InvariantCulture);
                var body = await File.ReadAllBytesAsync(file);

                Exception thrown;
                try
                {
                    using var context = JsonOperationContext.ShortTermSingleUse();
                    await (Task)throwMethod.Invoke(null, [context, Response(status, body), wrapException])!;
                    throw new InvalidOperationException($"{fileName}: ExceptionDispatcher.Throw did not throw");
                }
                catch (Exception e)
                {
                    thrown = e;
                }

                Exception read;
                {
                    using var context = JsonOperationContext.ShortTermSingleUse();
                    var request = new HttpRequestMessage(HttpMethod.Get, RequestUrl);
                    var task = (Task)readExceptionFromServer.Invoke(null, [context, request, Response(status, body), null])!;
                    await task;
                    read = (Exception)task.GetType().GetProperty("Result")!.GetValue(task)!;
                }

                cases.Add(new JsonObject
                {
                    ["file"] = $"{directory}/{fileName}",
                    ["status"] = (int)status,
                    ["throw"] = Describe(thrown),
                    ["read_from_server"] = Describe(read),
                });
            }
        }

        return new JsonObject
        {
            ["request_url"] = RequestUrl,
            ["cases"] = cases,
        };
    }

    // ExceptionDispatcher.GetType is Type.GetType(name), which finds types in Raven.Client and
    // System.Private.CoreLib only; Activator.CreateInstance(type, message) must then succeed.
    static JsonNode CoreLibExceptionTypes()
    {
        var names = new List<string>();
        foreach (var type in typeof(object).Assembly.GetTypes())
        {
            if (!typeof(Exception).IsAssignableFrom(type) || type.IsAbstract || type.IsGenericTypeDefinition)
                continue;
            if (Type.GetType(type.FullName!, throwOnError: false) != type)
                continue;
            try
            {
                Activator.CreateInstance(type, BindingFlags.Instance | BindingFlags.NonPublic | BindingFlags.Public, null, ["message"], null, null);
                names.Add(type.FullName!);
            }
            catch (Exception)
            {
                // ExceptionDispatcher falls back to a generic RavenException for these.
            }
        }
        names.Sort(StringComparer.Ordinal);
        return new JsonArray(names.Select(n => (JsonNode?)n).ToArray());
    }

    static HttpResponseMessage Response(HttpStatusCode status, byte[] body) => new(status)
    {
        Content = new ByteArrayContent(body),
    };

    static JsonNode Describe(Exception e)
    {
        var properties = new JsonObject();
        var type = e.GetType();
        const BindingFlags Instance = BindingFlags.Public | BindingFlags.Instance;
        foreach (var property in type.GetProperties(Instance).Where(p => p.DeclaringType != typeof(Exception)).OrderBy(p => p.Name, StringComparer.Ordinal))
        {
            if (property.GetIndexParameters().Length != 0)
                continue;
            properties[property.Name] = Value(property.GetValue(e));
        }
        foreach (var field in type.GetFields(Instance).OrderBy(f => f.Name, StringComparer.Ordinal))
            properties[field.Name] = Value(field.GetValue(e));

        return new JsonObject
        {
            ["type"] = type.FullName,
            ["message"] = Normalize(e.Message),
            ["inner"] = e.InnerException is null
                ? null
                : new JsonObject
                {
                    ["type"] = e.InnerException.GetType().FullName,
                    ["message"] = Normalize(e.InnerException.Message),
                },
            ["properties"] = properties,
        };

        static JsonNode? Value(object? value) => value switch
        {
            null => null,
            Topology => "<topology>",
            _ => JsonSerializer.SerializeToNode(value, value.GetType(), Output),
        };
    }

    // The only newline the client adds to these messages is in ExceptionDispatcher.Get:
    // "{Error}{Environment.NewLine}The server at {Url} responded with status code: {code}."
    static string Normalize(string message) =>
        message.Replace(Environment.NewLine + "The server at ", "\nThe server at ");
}

// The types DefaultGetCollectionName is run over (nested types report only their own name).
static class Fixtures
{
    public class User;
    public class Person;
    public class Category;
    public class Child;
    public class Mouse;
    public class Status;
    public class Matrix;
    public class OrderLine;
    public class Box<T>;
    public class Pair<T1, T2>;
    public class Outer
    {
        public class Inner;
    }
    public interface IShape;
    public abstract class Shape;
}
