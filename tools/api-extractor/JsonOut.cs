using System.Globalization;
using System.Text;
using System.Text.Json.Nodes;

namespace ApiExtractor;

/// <summary>
/// Writes JSON deterministically: two-space indentation, LF line endings, a trailing newline, keys in
/// insertion order, and non-ASCII text unescaped. To keep snapshots compact and line-diffable, an
/// object whose values are all scalars or short arrays of scalars goes on one line, as does a short
/// array of scalars. The children of objects passed as <c>expanded</c> (the <c>types</c> map) are
/// never put on one line.
/// </summary>
static class JsonOut
{
    const int InlineArrayLimit = 100;

    public static void WriteFile(string path, JsonNode root, params JsonObject[] expanded)
    {
        var dir = Path.GetDirectoryName(Path.GetFullPath(path));
        if (dir is not null)
        {
            Directory.CreateDirectory(dir);
        }
        File.WriteAllText(path, Serialize(root, expanded), new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));
    }

    public static string Serialize(JsonNode root, params JsonObject[] expanded)
    {
        var sb = new StringBuilder();
        new Writer(sb, [.. expanded]).Write(root, 0, inlineAllowed: true);
        sb.Append('\n');
        return sb.ToString();
    }

    sealed class Writer(StringBuilder sb, HashSet<JsonObject> expanded)
    {
        public void Write(JsonNode? node, int indent, bool inlineAllowed)
        {
            switch (node)
            {
                case JsonObject o:
                    WriteObject(o, indent, inlineAllowed);
                    break;
                case JsonArray a:
                    WriteArray(a, indent);
                    break;
                default:
                    WriteScalar(sb, node);
                    break;
            }
        }

        void WriteObject(JsonObject o, int indent, bool inlineAllowed)
        {
            if (o.Count == 0)
            {
                sb.Append("{}");
                return;
            }
            if (inlineAllowed && IsFlat(o))
            {
                sb.Append("{ ");
                var first = true;
                foreach (var (key, value) in o)
                {
                    if (!first)
                    {
                        sb.Append(", ");
                    }
                    first = false;
                    WriteString(sb, key);
                    sb.Append(": ");
                    if (value is JsonArray a)
                    {
                        WriteInlineArray(sb, a);
                    }
                    else
                    {
                        WriteScalar(sb, value);
                    }
                }
                sb.Append(" }");
                return;
            }

            sb.Append("{\n");
            var childrenInline = !expanded.Contains(o);
            var i = 0;
            foreach (var (key, value) in o)
            {
                sb.Append(' ', indent + 2);
                WriteString(sb, key);
                sb.Append(": ");
                Write(value, indent + 2, childrenInline);
                sb.Append(++i < o.Count ? ",\n" : "\n");
            }
            sb.Append(' ', indent).Append('}');
        }

        void WriteArray(JsonArray a, int indent)
        {
            if (a.Count == 0)
            {
                sb.Append("[]");
                return;
            }
            if (IsShortScalarArray(a))
            {
                WriteInlineArray(sb, a);
                return;
            }

            sb.Append("[\n");
            for (var i = 0; i < a.Count; i++)
            {
                sb.Append(' ', indent + 2);
                Write(a[i], indent + 2, inlineAllowed: true);
                sb.Append(i + 1 < a.Count ? ",\n" : "\n");
            }
            sb.Append(' ', indent).Append(']');
        }
    }

    static bool IsScalar(JsonNode? node) => node is null or JsonValue;

    static bool IsShortScalarArray(JsonArray a)
    {
        if (!a.All(IsScalar))
        {
            return false;
        }
        var inline = new StringBuilder();
        WriteInlineArray(inline, a);
        return inline.Length <= InlineArrayLimit;
    }

    static bool IsFlat(JsonObject o) =>
        o.All(kv => IsScalar(kv.Value) || (kv.Value is JsonArray a && IsShortScalarArray(a)));

    static void WriteInlineArray(StringBuilder sb, JsonArray a)
    {
        sb.Append('[');
        for (var i = 0; i < a.Count; i++)
        {
            if (i > 0)
            {
                sb.Append(", ");
            }
            WriteScalar(sb, a[i]);
        }
        sb.Append(']');
    }

    static void WriteScalar(StringBuilder sb, JsonNode? node)
    {
        switch (node)
        {
            case null:
                sb.Append("null");
                break;
            case JsonValue v when v.TryGetValue<string>(out var s):
                WriteString(sb, s);
                break;
            case JsonValue v when v.TryGetValue<bool>(out var b):
                sb.Append(b ? "true" : "false");
                break;
            case JsonValue v when v.TryGetValue<int>(out var i):
                sb.Append(i.ToString(CultureInfo.InvariantCulture));
                break;
            case JsonValue v when v.TryGetValue<long>(out var l):
                sb.Append(l.ToString(CultureInfo.InvariantCulture));
                break;
            case JsonValue v when v.TryGetValue<ulong>(out var u):
                sb.Append(u.ToString(CultureInfo.InvariantCulture));
                break;
            default:
                throw new InvalidOperationException($"unsupported JSON value {node.ToJsonString()}");
        }
    }

    static void WriteString(StringBuilder sb, string s)
    {
        sb.Append('"');
        for (var i = 0; i < s.Length; i++)
        {
            var c = s[i];
            switch (c)
            {
                case '"':
                    sb.Append("\\\"");
                    break;
                case '\\':
                    sb.Append("\\\\");
                    break;
                case '\n':
                    sb.Append("\\n");
                    break;
                case '\r':
                    sb.Append("\\r");
                    break;
                case '\t':
                    sb.Append("\\t");
                    break;
                default:
                    var lonelySurrogate = char.IsHighSurrogate(c)
                        ? i + 1 >= s.Length || !char.IsLowSurrogate(s[i + 1])
                        : char.IsLowSurrogate(c) && (i == 0 || !char.IsHighSurrogate(s[i - 1]));
                    if (c < 0x20 || lonelySurrogate)
                    {
                        sb.Append("\\u").Append(((int)c).ToString("x4", CultureInfo.InvariantCulture));
                    }
                    else
                    {
                        sb.Append(c);
                    }
                    break;
            }
        }
        sb.Append('"');
    }
}
