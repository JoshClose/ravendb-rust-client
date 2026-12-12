using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Raven.Client.Documents.Conventions;
using Raven.Client.Http;
using Sparrow.Json;
using Sparrow.Json.Parsing;

/// <summary>The cases of one area, written to one JSON file.</summary>
public sealed class Fixtures
{
    public const BindingFlags All = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;

    public readonly DocumentConventions Conventions = new() { UseHttpCompression = false };
    public readonly JsonOperationContext Ctx = JsonOperationContext.ShortTermSingleUse();
    public readonly ServerNode Node = new() { Url = "http://127.0.0.1:8080", Database = "db" };
    public static readonly Assembly ClientAssembly = typeof(DocumentConventions).Assembly;

    private readonly JsonObject _requests = new();
    private readonly JsonObject _json = new();

    public int Count => _requests.Count + _json.Count;

    /// <summary>Records the request <paramref name="make"/>'s command builds for the node.</summary>
    public async Task Case(string name, Func<object> make)
    {
        var entry = new JsonObject();
        try
        {
            var command = make();
            var createRequest = command.GetType().GetMethod("CreateRequest", All,
                new[] { typeof(JsonOperationContext), typeof(ServerNode), typeof(string).MakeByRefType() })!;
            var invokeArgs = new object[] { Ctx, Node, null };
            HttpRequestMessage request;
            try
            {
                request = (HttpRequestMessage)createRequest.Invoke(command, invokeArgs)!;
            }
            catch (TargetInvocationException e) when (e.InnerException != null)
            {
                throw e.InnerException;
            }
            var url = (string)invokeArgs[2]!;

            string body = null;
            if (request.Content != null)
                body = await request.Content.ReadAsStringAsync();

            var headers = new JsonObject();
            foreach (var h in request.Headers)
                headers[h.Key] = string.Join(", ", h.Value);
            if (request.Content != null)
                foreach (var h in request.Content.Headers)
                    headers[h.Key] = string.Join(", ", h.Value);

            entry["method"] = request.Method.Method;
            entry["url"] = url;
            entry["headers"] = headers;
            entry["body"] = body;
            entry["is_read_request"] = (bool)GetProp(command, "IsReadRequest")!;
            entry["response_type"] = GetProp(command, "ResponseType")!.ToString();
            entry["selected_node_tag"] = (string)GetProp(command, "SelectedNodeTag");
            var timeout = (TimeSpan?)GetProp(command, "Timeout");
            entry["timeout"] = timeout?.ToString("c");
            entry["raft"] = command.GetType().GetInterfaces().Any(i => i.FullName == "Raven.Client.Http.IRaftCommand");
        }
        catch (Exception e)
        {
            // Argument checks: the Rust port must fail the same way.
            entry = new JsonObject { ["error"] = $"{e.GetType().Name}: {e.Message}" };
        }
        _requests[name] = entry;
    }

    /// <summary>Records <paramref name="json"/> (a <c>ToJson()</c> result) as C# writes it.</summary>
    public void Dynamic(string name, DynamicJsonValue json)
    {
        using var blittable = Ctx.ReadObject(json, name);
        _json[name] = blittable.ToString();
    }

    /// <summary>Records <paramref name="value"/> as the default serializer writes it (the form
    /// used inside a <c>DatabaseRecord</c>).</summary>
    public void Serialized(string name, object value)
    {
        var defaultConventions = (DocumentConventions)typeof(DocumentConventions)
            .GetField("Default", BindingFlags.NonPublic | BindingFlags.Static)!.GetValue(null)!;
        using var blittable = defaultConventions.Serialization.DefaultConverter.ToBlittable(value, Ctx);
        _json[name] = blittable.ToString();
    }

    public static object GetProp(object obj, string name)
    {
        for (var t = obj.GetType(); t != null; t = t.BaseType)
        {
            var p = t.GetProperty(name, All | BindingFlags.DeclaredOnly);
            if (p != null)
                return p.GetValue(obj);
        }
        throw new MissingMemberException(obj.GetType().FullName, name);
    }

    /// <summary>Creates an instance of an internal or private client type.</summary>
    public static object Construct(string typeName, params object[] ctorArgs)
    {
        var type = ClientAssembly.GetType(typeName, throwOnError: true)!;
        try
        {
            return Activator.CreateInstance(type, All, binder: null, args: ctorArgs, culture: null)!;
        }
        catch (TargetInvocationException e) when (e.InnerException != null)
        {
            throw e.InnerException;
        }
    }

    public void Write(string path)
    {
        var root = new JsonObject { ["requests"] = _requests, ["json"] = _json };
        var options = new JsonSerializerOptions { WriteIndented = true, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
        var text = root.ToJsonString(options).Replace("\r\n", "\n") + "\n";
        File.WriteAllText(path, text, new UTF8Encoding(false));
    }
}
