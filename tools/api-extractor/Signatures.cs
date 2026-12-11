using System.Collections.Immutable;
using System.Globalization;
using System.Reflection.Metadata;
using System.Text;

namespace ApiExtractor;

/// <summary>
/// A type as written in a signature, decoded straight from metadata. Decoding never resolves
/// references, so a type from an assembly we can't load still gets its full name.
/// </summary>
abstract record TRef;

sealed record PrimitiveRef(string Keyword) : TRef;

sealed record GenericParamRef(string Name) : TRef;

sealed record ArrayRef(TRef Element, int Rank) : TRef;

sealed record PointerRef(TRef Element) : TRef;

sealed record ByRefRef(TRef Element) : TRef;

sealed record ModifiedRef(TRef Inner, TRef Modifier, bool IsRequired) : TRef;

sealed record FunctionPointerRef(TRef Return, ImmutableArray<TRef> Parameters) : TRef;

/// <summary>
/// A named type. <see cref="RawSegments"/> holds metadata names from the outermost declaring type
/// inwards (<c>Outer`1</c>, <c>Inner</c>); <see cref="Args"/> holds the generic arguments of all
/// segments in order. <see cref="Assembly"/> is the referenced assembly's simple name, or null for a
/// type defined in the assembly being dumped.
/// </summary>
sealed record NamedRef(string Namespace, ImmutableArray<string> RawSegments, string? Assembly, bool IsValueType) : TRef
{
    public ImmutableArray<TRef> Args { get; init; } = [];

    /// <summary>Reflection-style full name of the definition: <c>Ns.Outer`1+Inner</c>.</summary>
    public string MetadataName => (Namespace.Length > 0 ? Namespace + "." : "") + string.Join('+', RawSegments);

    /// <summary>C#-style full name without generic arguments: <c>Ns.Outer.Inner</c>.</summary>
    public string DisplayName => (Namespace.Length > 0 ? Namespace + "." : "") + string.Join('.', RawSegments.Select(s => SplitArity(s).Name));

    public int OwnArity => SplitArity(RawSegments[^1]).Arity;

    public bool Is(string ns, string name) => Namespace == ns && RawSegments.Length == 1 && RawSegments[0] == name;

    public static (string Name, int Arity) SplitArity(string raw)
    {
        var tick = raw.LastIndexOf('`');
        if (tick > 0 && int.TryParse(raw.AsSpan(tick + 1), NumberStyles.None, CultureInfo.InvariantCulture, out var arity))
        {
            return (raw[..tick], arity);
        }
        return (raw, 0);
    }
}

/// <summary>Names of the generic parameters in scope, for decoding <c>!0</c> and <c>!!0</c>.</summary>
sealed record GenericContext(ImmutableArray<string> TypeParameters, ImmutableArray<string> MethodParameters)
{
    public static readonly GenericContext Empty = new([], []);
}

/// <summary>Formats <see cref="TRef"/>s as C# type names: keywords for primitives, otherwise full names.</summary>
static class TypeNames
{
    static readonly Dictionary<string, string> SystemKeywords = new(StringComparer.Ordinal)
    {
        ["Boolean"] = "bool",
        ["Byte"] = "byte",
        ["SByte"] = "sbyte",
        ["Char"] = "char",
        ["Int16"] = "short",
        ["UInt16"] = "ushort",
        ["Int32"] = "int",
        ["UInt32"] = "uint",
        ["Int64"] = "long",
        ["UInt64"] = "ulong",
        ["Single"] = "float",
        ["Double"] = "double",
        ["Decimal"] = "decimal",
        ["String"] = "string",
        ["Object"] = "object",
        ["Void"] = "void",
    };

    public static string Keyword(PrimitiveTypeCode code) => code switch
    {
        PrimitiveTypeCode.Boolean => "bool",
        PrimitiveTypeCode.Byte => "byte",
        PrimitiveTypeCode.SByte => "sbyte",
        PrimitiveTypeCode.Char => "char",
        PrimitiveTypeCode.Int16 => "short",
        PrimitiveTypeCode.UInt16 => "ushort",
        PrimitiveTypeCode.Int32 => "int",
        PrimitiveTypeCode.UInt32 => "uint",
        PrimitiveTypeCode.Int64 => "long",
        PrimitiveTypeCode.UInt64 => "ulong",
        PrimitiveTypeCode.Single => "float",
        PrimitiveTypeCode.Double => "double",
        PrimitiveTypeCode.String => "string",
        PrimitiveTypeCode.Object => "object",
        PrimitiveTypeCode.Void => "void",
        PrimitiveTypeCode.IntPtr => "System.IntPtr",
        PrimitiveTypeCode.UIntPtr => "System.UIntPtr",
        PrimitiveTypeCode.TypedReference => "System.TypedReference",
        _ => code.ToString(),
    };

    /// <summary>True for <c>System.Int32</c> and friends written as named types.</summary>
    public static bool IsKeywordType(NamedRef n) =>
        n.Namespace == "System" && n.RawSegments.Length == 1 && SystemKeywords.ContainsKey(n.RawSegments[0]);

    public static bool IsNullable(NamedRef n) => n.Is("System", "Nullable`1") && n.Args.Length == 1;

    /// <summary>Formats <paramref name="type"/>; <paramref name="qualify"/> false drops the outer namespace.</summary>
    public static string Format(TRef type, bool qualify = true)
    {
        var sb = new StringBuilder();
        Append(sb, type, qualify);
        return sb.ToString();
    }

    static void Append(StringBuilder sb, TRef type, bool qualify)
    {
        switch (type)
        {
            case PrimitiveRef p:
                sb.Append(p.Keyword);
                break;
            case GenericParamRef g:
                sb.Append(g.Name);
                break;
            case ModifiedRef { Inner: ByRefRef r, Modifier: NamedRef mod } when mod.Is("System.Runtime.InteropServices", "InAttribute"):
                sb.Append("ref readonly ");
                Append(sb, r.Element, true);
                break;
            case ModifiedRef m:
                Append(sb, m.Inner, qualify);
                break;
            case ByRefRef r:
                sb.Append("ref ");
                Append(sb, r.Element, true);
                break;
            case PointerRef p:
                Append(sb, p.Element, true);
                sb.Append('*');
                break;
            case ArrayRef a:
                Append(sb, a.Element, true);
                sb.Append('[').Append(',', a.Rank - 1).Append(']');
                break;
            case FunctionPointerRef f:
                sb.Append("delegate*<");
                foreach (var p in f.Parameters)
                {
                    Append(sb, p, true);
                    sb.Append(", ");
                }
                Append(sb, f.Return, true);
                sb.Append('>');
                break;
            case NamedRef n:
                AppendNamed(sb, n, qualify);
                break;
        }
    }

    /// <summary>The elements of a <c>System.ValueTuple</c> with two or more of them, flattening <c>TRest</c>.</summary>
    static List<TRef>? TupleElements(NamedRef n)
    {
        if (n.Namespace != "System" || n.RawSegments.Length != 1)
        {
            return null;
        }
        var (name, arity) = NamedRef.SplitArity(n.RawSegments[0]);
        if (name != "ValueTuple" || arity < 2 || n.Args.Length != arity)
        {
            return null;
        }
        var elements = n.Args.Take(Math.Min(arity, 7)).ToList();
        if (arity == 8)
        {
            if (n.Args[7] is NamedRef rest && TupleElements(rest) is { } more)
            {
                elements.AddRange(more);
            }
            else
            {
                return null;
            }
        }
        return elements;
    }

    static void AppendNamed(StringBuilder sb, NamedRef n, bool qualify)
    {
        if (IsNullable(n))
        {
            Append(sb, n.Args[0], true);
            sb.Append('?');
            return;
        }
        if (n.Args.Length == 0 && IsKeywordType(n))
        {
            sb.Append(SystemKeywords[n.RawSegments[0]]);
            return;
        }
        if (TupleElements(n) is { } elements)
        {
            sb.Append('(');
            for (var i = 0; i < elements.Count; i++)
            {
                if (i > 0)
                {
                    sb.Append(", ");
                }
                Append(sb, elements[i], true);
            }
            sb.Append(')');
            return;
        }

        if (qualify && n.Namespace.Length > 0)
        {
            sb.Append(n.Namespace).Append('.');
        }
        var next = 0;
        for (var i = 0; i < n.RawSegments.Length; i++)
        {
            if (i > 0)
            {
                sb.Append('.');
            }
            var (name, arity) = NamedRef.SplitArity(n.RawSegments[i]);
            sb.Append(name);
            if (arity == 0)
            {
                continue;
            }
            sb.Append('<');
            if (n.Args.Length == 0)
            {
                // An open generic type, as in typeof(List<>).
                sb.Append(',', arity - 1);
            }
            else
            {
                for (var j = 0; j < arity; j++)
                {
                    if (j > 0)
                    {
                        sb.Append(", ");
                    }
                    if (next < n.Args.Length)
                    {
                        Append(sb, n.Args[next++], true);
                    }
                }
            }
            sb.Append('>');
        }
    }
}

/// <summary>
/// Decodes signatures, handles and custom attribute blobs of one assembly into <see cref="TRef"/>s.
/// Only <see cref="GetUnderlyingEnumType"/> needs to resolve anything; it delegates to the caller.
/// </summary>
sealed class SignatureDecoder(MetadataReader md, Func<NamedRef, PrimitiveTypeCode> enumUnderlyingType)
    : ISignatureTypeProvider<TRef, GenericContext>, ICustomAttributeTypeProvider<TRef>
{
    const byte ValueTypeKind = (byte)SignatureTypeKind.ValueType;

    public TRef Decode(EntityHandle handle, GenericContext context) => handle.Kind switch
    {
        HandleKind.TypeDefinition => GetTypeFromDefinition(md, (TypeDefinitionHandle)handle, 0),
        HandleKind.TypeReference => GetTypeFromReference(md, (TypeReferenceHandle)handle, 0),
        HandleKind.TypeSpecification => md.GetTypeSpecification((TypeSpecificationHandle)handle).DecodeSignature(this, context),
        _ => throw new BadImageFormatException($"unexpected type handle kind {handle.Kind}"),
    };

    public TRef GetPrimitiveType(PrimitiveTypeCode typeCode) => new PrimitiveRef(TypeNames.Keyword(typeCode));

    public TRef GetTypeFromDefinition(MetadataReader reader, TypeDefinitionHandle handle, byte rawTypeKind)
    {
        var definition = reader.GetTypeDefinition(handle);
        var segments = new List<string> { reader.GetString(definition.Name) };
        var outermost = definition;
        while (outermost.GetDeclaringType() is { IsNil: false } declaring)
        {
            outermost = reader.GetTypeDefinition(declaring);
            segments.Add(reader.GetString(outermost.Name));
        }
        segments.Reverse();

        var isValueType = rawTypeKind == ValueTypeKind;
        if (rawTypeKind == 0 && definition.BaseType.Kind == HandleKind.TypeReference)
        {
            var baseRef = reader.GetTypeReference((TypeReferenceHandle)definition.BaseType);
            isValueType = reader.GetString(baseRef.Namespace) == "System"
                && reader.GetString(baseRef.Name) is "ValueType" or "Enum";
        }
        return new NamedRef(reader.GetString(outermost.Namespace), [.. segments], null, isValueType);
    }

    public TRef GetTypeFromReference(MetadataReader reader, TypeReferenceHandle handle, byte rawTypeKind)
    {
        var reference = reader.GetTypeReference(handle);
        var segments = new List<string> { reader.GetString(reference.Name) };
        while (reference.ResolutionScope.Kind == HandleKind.TypeReference)
        {
            reference = reader.GetTypeReference((TypeReferenceHandle)reference.ResolutionScope);
            segments.Add(reader.GetString(reference.Name));
        }
        segments.Reverse();

        var scope = reference.ResolutionScope;
        var assembly = scope.Kind == HandleKind.AssemblyReference
            ? reader.GetString(reader.GetAssemblyReference((AssemblyReferenceHandle)scope).Name)
            : null;
        return new NamedRef(reader.GetString(reference.Namespace), [.. segments], assembly, rawTypeKind == ValueTypeKind);
    }

    public TRef GetTypeFromSpecification(MetadataReader reader, GenericContext genericContext, TypeSpecificationHandle handle, byte rawTypeKind) =>
        reader.GetTypeSpecification(handle).DecodeSignature(this, genericContext);

    public TRef GetSZArrayType(TRef elementType) => new ArrayRef(elementType, 1);

    public TRef GetArrayType(TRef elementType, ArrayShape shape) => new ArrayRef(elementType, Math.Max(shape.Rank, 1));

    public TRef GetByReferenceType(TRef elementType) => new ByRefRef(elementType);

    public TRef GetPointerType(TRef elementType) => new PointerRef(elementType);

    public TRef GetPinnedType(TRef elementType) => elementType;

    public TRef GetGenericInstantiation(TRef genericType, ImmutableArray<TRef> typeArguments) =>
        genericType is NamedRef n ? n with { Args = typeArguments } : genericType;

    public TRef GetGenericTypeParameter(GenericContext genericContext, int index) =>
        new GenericParamRef(index < genericContext.TypeParameters.Length ? genericContext.TypeParameters[index] : $"T{index}");

    public TRef GetGenericMethodParameter(GenericContext genericContext, int index) =>
        new GenericParamRef(index < genericContext.MethodParameters.Length ? genericContext.MethodParameters[index] : $"M{index}");

    public TRef GetFunctionPointerType(MethodSignature<TRef> signature) =>
        new FunctionPointerRef(signature.ReturnType, signature.ParameterTypes);

    public TRef GetModifiedType(TRef modifier, TRef unmodifiedType, bool isRequired) =>
        new ModifiedRef(unmodifiedType, modifier, isRequired);

    // ICustomAttributeTypeProvider

    public TRef GetSystemType() => new NamedRef("System", ["Type"], null, false);

    public bool IsSystemType(TRef type) => type is NamedRef n && n.Is("System", "Type");

    public PrimitiveTypeCode GetUnderlyingEnumType(TRef type) =>
        type is NamedRef n ? enumUnderlyingType(n) : throw new BadImageFormatException($"{type} is not an enum");

    /// <summary>Parses <c>Ns.Outer+Inner, Assembly, Version=…</c> as found in attribute blobs.</summary>
    public TRef GetTypeFromSerializedName(string name)
    {
        string? assembly = null;
        var typeName = name;
        var depth = 0;
        for (var i = 0; i < name.Length; i++)
        {
            switch (name[i])
            {
                case '[':
                    depth++;
                    break;
                case ']':
                    depth--;
                    break;
                case ',' when depth == 0:
                    typeName = name[..i];
                    assembly = name[(i + 1)..].Split(',')[0].Trim();
                    i = name.Length;
                    break;
            }
        }
        var bracket = typeName.IndexOf('[');
        if (bracket >= 0)
        {
            typeName = typeName[..bracket];
        }
        var segments = typeName.Trim().Split('+');
        var dot = segments[0].LastIndexOf('.');
        var ns = dot >= 0 ? segments[0][..dot] : "";
        segments[0] = segments[0][(dot + 1)..];
        return new NamedRef(ns, [.. segments], assembly, false);
    }
}
