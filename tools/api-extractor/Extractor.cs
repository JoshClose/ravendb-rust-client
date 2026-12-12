using System.Collections.Immutable;
using System.Globalization;
using System.Reflection;
using System.Reflection.Metadata;
using System.Reflection.Metadata.Ecma335;
using System.Text;
using System.Text.Json.Nodes;

namespace ApiExtractor;

/// <summary>
/// Builds the <c>types</c> object of a snapshot. The <see cref="MetadataLoadContext"/> supplies the
/// type model and resolves references (enum members, attribute enum arguments); signatures and
/// attribute blobs are decoded from metadata with <see cref="SignatureDecoder"/>, which never needs
/// a reference to resolve. Anything that can't be resolved is written by name and counted in
/// <see cref="Diagnostics"/>; a member that can't be read at all becomes an <c>"unreadable"</c> stub.
///
/// <para>Shape of one type entry (keys omitted when empty, false or default):</para>
/// <code>
/// "Ns.Outer+Inner`1": {
///   "namespace", "name" (C# name inside the namespace, e.g. "Outer.Inner&lt;T&gt;"),
///   "kind" (class|struct|interface|enum|delegate), "visibility" (absent = public),
///   "modifiers" ([static|abstract|sealed|readonly|ref]), "generic_parameters" ([{name, variance, constraints}]),
///   "base_type", "base_type_id" (key of the base type's own entry, when it has one),
///   "interfaces", "declaring_type", "nested_types", "obsolete" ({message, error}), "attributes",
///   "underlying_type" + "values" ([{name, value}]) for enums, "invoke" ({return_type, parameters}) for delegates,
///   "constructors", "properties", "fields", "events", "methods"
/// }
/// </code>
/// Members: properties {name, type, get, set, init, modifiers, parameters}, fields {name, type,
/// visibility, modifiers, value}, events {name, type, visibility, modifiers}, methods {name,
/// visibility, modifiers, return_type, generic_parameters, parameters}, constructors {visibility,
/// parameters}; each may carry obsolete and attributes. Parameters are {name, type, modifier
/// (this|params|ref|out|in), default}. Members are declared-only: walk base_type_id for inherited ones.
/// </summary>
sealed class Extractor
{
    /// <summary>Attributes worth reporting. Obsolete has its own key; compiler plumbing is folded into modifiers.</summary>
    static readonly HashSet<string> ReportedAttributes = new(StringComparer.Ordinal)
    {
        "System.FlagsAttribute",
        "System.ComponentModel.EditorBrowsableAttribute",
        "System.Diagnostics.CodeAnalysis.ExperimentalAttribute",
        "System.Runtime.CompilerServices.ModuleInitializerAttribute",
        "Newtonsoft.Json.JsonConverterAttribute",
        "Newtonsoft.Json.JsonExtensionDataAttribute",
        "Newtonsoft.Json.JsonIgnoreAttribute",
        "Newtonsoft.Json.JsonObjectAttribute",
        "Newtonsoft.Json.JsonPropertyAttribute",
        "Newtonsoft.Json.JsonRequiredAttribute",
        "System.Runtime.Serialization.DataContractAttribute",
        "System.Runtime.Serialization.DataMemberAttribute",
        "System.Runtime.Serialization.IgnoreDataMemberAttribute",
        "System.Text.Json.Serialization.JsonIgnoreAttribute",
        "System.Text.Json.Serialization.JsonPropertyNameAttribute",
        "System.ComponentModel.DescriptionAttribute",
        "Sparrow.Json.JsonDeserializationIgnoreAttribute",
        "Sparrow.Json.JsonDeserializationStringDictionaryAttribute",
        "Sparrow.Json.CreateFromBlittableJsonAttribute",
        "Raven.Client.ServerWide.Operations.Certificates.SecurityClearanceAttribute",
    };

    const string ObsoleteAttribute = "System.ObsoleteAttribute";
    const string ParamArrayAttribute = "System.ParamArrayAttribute";
    const string ParamCollectionAttribute = "System.Runtime.CompilerServices.ParamCollectionAttribute";
    const string ExtensionAttribute = "System.Runtime.CompilerServices.ExtensionAttribute";
    const string IsReadOnlyAttribute = "System.Runtime.CompilerServices.IsReadOnlyAttribute";
    const string IsByRefLikeAttribute = "System.Runtime.CompilerServices.IsByRefLikeAttribute";
    const string IsUnmanagedAttribute = "System.Runtime.CompilerServices.IsUnmanagedAttribute";
    const string RequiredMemberAttribute = "System.Runtime.CompilerServices.RequiredMemberAttribute";
    const string RequiresLocationAttribute = "System.Runtime.CompilerServices.RequiresLocationAttribute";
    const string DecimalConstantAttribute = "System.Runtime.CompilerServices.DecimalConstantAttribute";

    readonly MetadataLoadContext _mlc;
    readonly Assembly _assembly;
    readonly MetadataReader _md;
    readonly SignatureDecoder _sig;
    readonly Diagnostics _diag;
    readonly SortedDictionary<string, int>? _attributeCensus;
    readonly Dictionary<string, Type?> _resolved = new(StringComparer.Ordinal);
    readonly Dictionary<string, List<(string Name, decimal Value)>?> _enumMembers = new(StringComparer.Ordinal);

    sealed record Attr(string Name, CustomAttribute Value);

    public Extractor(MetadataLoadContext mlc, Assembly assembly, MetadataReader md, Diagnostics diag, bool attributeCensus)
    {
        _mlc = mlc;
        _assembly = assembly;
        _md = md;
        _diag = diag;
        _sig = new SignatureDecoder(md, EnumUnderlyingType);
        _attributeCensus = attributeCensus ? new(StringComparer.Ordinal) : null;
    }

    public int TypeCount { get; private set; }

    public int MemberCount { get; private set; }

    /// <summary>Attribute type names seen on public API, with counts (only with the census enabled).</summary>
    public IReadOnlyDictionary<string, int> AttributeCensus => _attributeCensus ?? [];

    public JsonObject ExtractTypes()
    {
        var entries = new SortedDictionary<string, JsonObject>(StringComparer.Ordinal);
        foreach (var type in _assembly.GetTypes())
        {
            if (!IsVisible(type) || type.Name.Contains('<'))
            {
                continue;
            }
            var handle = MetadataTokens.TypeDefinitionHandle(type.MetadataToken);
            var self = (NamedRef)_sig.GetTypeFromDefinition(_md, handle, 0);
            try
            {
                entries[self.MetadataName] = ExtractType(type, handle, self);
            }
            catch (Exception e)
            {
                _diag.Degrade($"{self.MetadataName}: type unreadable ({e.GetType().Name}: {e.Message})");
                entries[self.MetadataName] = new JsonObject
                {
                    ["namespace"] = self.Namespace,
                    ["name"] = TypeNames.Format(self, qualify: false),
                    ["unreadable"] = true,
                };
            }
        }

        TypeCount = entries.Count;
        var result = new JsonObject();
        foreach (var (id, entry) in entries)
        {
            result[id] = entry;
        }
        return result;
    }

    static bool IsVisible(Type type)
    {
        if (!type.IsNested)
        {
            return type.IsPublic;
        }
        var declaring = type.DeclaringType;
        if (declaring is null || !IsVisible(declaring))
        {
            return false;
        }
        return type.IsNestedPublic || ((type.IsNestedFamily || type.IsNestedFamORAssem) && !declaring.IsSealed);
    }

    string IdOf(Type type) =>
        ((NamedRef)_sig.GetTypeFromDefinition(_md, MetadataTokens.TypeDefinitionHandle(type.MetadataToken), 0)).MetadataName;

    JsonObject ExtractType(Type type, TypeDefinitionHandle handle, NamedRef self)
    {
        var td = _md.GetTypeDefinition(handle);
        var genericHandles = td.GetGenericParameters().ToList();
        var typeParameters = genericHandles.Select(h => _md.GetString(_md.GetGenericParameter(h).Name)).ToImmutableArray();
        var context = new GenericContext(typeParameters, []);
        var withParameters = self with { Args = [.. typeParameters.Select(n => (TRef)new GenericParamRef(n))] };
        var attrs = ReadAttributes(td.GetCustomAttributes());

        var baseType = td.BaseType.IsNil ? null : _sig.Decode(td.BaseType, context);
        var baseName = (baseType as NamedRef)?.MetadataName;
        var isInterface = (td.Attributes & TypeAttributes.Interface) != 0;
        var kind = isInterface ? "interface" : baseName switch
        {
            "System.Enum" => "enum",
            "System.ValueType" => "struct",
            "System.MulticastDelegate" => "delegate",
            _ => "class",
        };

        var o = new JsonObject
        {
            ["namespace"] = self.Namespace,
            ["name"] = TypeNames.Format(withParameters, qualify: false),
            ["kind"] = kind,
        };

        var visibility = !type.IsNested || type.IsNestedPublic ? "public" : type.IsNestedFamORAssem ? "protected internal" : "protected";
        if (visibility != "public")
        {
            o["visibility"] = visibility;
        }

        var modifiers = new List<string>();
        if (kind == "class")
        {
            if (type.IsAbstract && type.IsSealed)
            {
                modifiers.Add("static");
            }
            else if (type.IsAbstract)
            {
                modifiers.Add("abstract");
            }
            else if (type.IsSealed)
            {
                modifiers.Add("sealed");
            }
        }
        else if (kind == "struct")
        {
            if (Has(attrs, IsReadOnlyAttribute))
            {
                modifiers.Add("readonly");
            }
            if (Has(attrs, IsByRefLikeAttribute))
            {
                modifiers.Add("ref");
            }
        }
        AddStrings(o, "modifiers", modifiers);

        // Nested types re-declare their declaring types' generic parameters; list only their own.
        var own = self.OwnArity;
        if (own > 0 && own <= genericHandles.Count)
        {
            o["generic_parameters"] = GenericParameters(genericHandles.Skip(genericHandles.Count - own), context);
        }

        if (baseType is not null && kind == "class" && baseName != "System.Object")
        {
            o["base_type"] = TypeNames.Format(baseType);
            if (baseType is NamedRef baseNamed)
            {
                o["base_type_id"] = baseNamed.MetadataName;
            }
        }

        var interfaces = td.GetInterfaceImplementations()
            .Select(h => _sig.Decode(_md.GetInterfaceImplementation(h).Interface, context))
            .Where(IsVisibleReference)
            .Select(t => TypeNames.Format(t))
            .Distinct()
            .Order(StringComparer.Ordinal)
            .ToList();
        AddStrings(o, "interfaces", interfaces);

        if (type.IsNested && type.DeclaringType is { } declaring)
        {
            o["declaring_type"] = IdOf(declaring);
        }
        var nested = type.GetNestedTypes(BindingFlags.Public | BindingFlags.NonPublic)
            .Where(t => IsVisible(t) && !t.Name.Contains('<'))
            .Select(IdOf)
            .Order(StringComparer.Ordinal)
            .ToList();
        AddStrings(o, "nested_types", nested);

        AddObsoleteAndAttributes(o, attrs, self.MetadataName);

        switch (kind)
        {
            case "enum":
                AddEnumValues(o, td, context);
                break;
            case "delegate":
                AddDelegateSignature(o, td, context);
                break;
            default:
                AddMembers(o, td, context, isInterface, type.IsSealed, self.MetadataName);
                break;
        }
        return o;
    }

    // ---- members ----------------------------------------------------------------------------

    void AddMembers(JsonObject o, TypeDefinition td, GenericContext context, bool isInterface, bool isSealed, string typeId)
    {
        var accessors = new HashSet<MethodDefinitionHandle>();
        var properties = new List<(string Key, JsonObject Entry)>();
        foreach (var handle in td.GetProperties())
        {
            var pd = _md.GetPropertyDefinition(handle);
            var acc = pd.GetAccessors();
            accessors.Add(acc.Getter);
            accessors.Add(acc.Setter);
            accessors.UnionWith(acc.Others);
            Collect(properties, typeId, _md.GetString(pd.Name), () => Property(pd, context, isInterface, isSealed));
        }

        var events = new List<(string Key, JsonObject Entry)>();
        foreach (var handle in td.GetEvents())
        {
            var ed = _md.GetEventDefinition(handle);
            var acc = ed.GetAccessors();
            accessors.Add(acc.Adder);
            accessors.Add(acc.Remover);
            accessors.Add(acc.Raiser);
            accessors.UnionWith(acc.Others);
            Collect(events, typeId, _md.GetString(ed.Name), () => Event(ed, context, isInterface, isSealed));
        }

        var fields = new List<(string Key, JsonObject Entry)>();
        foreach (var handle in td.GetFields())
        {
            var fd = _md.GetFieldDefinition(handle);
            Collect(fields, typeId, _md.GetString(fd.Name), () => Field(fd, context, isSealed));
        }

        var constructors = new List<(string Key, JsonObject Entry)>();
        var methods = new List<(string Key, JsonObject Entry)>();
        foreach (var handle in td.GetMethods())
        {
            if (accessors.Contains(handle))
            {
                continue;
            }
            var md = _md.GetMethodDefinition(handle);
            var name = _md.GetString(md.Name);
            Collect(name == ".ctor" ? constructors : methods, typeId, name, () => Method(md, name, context, isInterface, isSealed));
        }

        AddSorted(o, "constructors", constructors);
        AddSorted(o, "properties", properties);
        AddSorted(o, "fields", fields);
        AddSorted(o, "events", events);
        AddSorted(o, "methods", methods);
    }

    /// <summary>Runs one member's extraction; a failure degrades to a stub instead of aborting.</summary>
    void Collect(List<(string Key, JsonObject Entry)> list, string typeId, string name, Func<(string Key, JsonObject Entry)?> extract)
    {
        (string Key, JsonObject Entry)? entry;
        try
        {
            entry = extract();
        }
        catch (Exception e)
        {
            _diag.Degrade($"{typeId}.{name}: member unreadable ({e.GetType().Name}: {e.Message})");
            entry = (name + "?", new JsonObject { ["name"] = name, ["unreadable"] = true });
        }
        if (entry is { } value)
        {
            list.Add(value);
            MemberCount++;
        }
    }

    static void AddSorted(JsonObject o, string key, List<(string Key, JsonObject Entry)> entries)
    {
        if (entries.Count == 0)
        {
            return;
        }
        entries.Sort((a, b) => string.CompareOrdinal(a.Key, b.Key));
        o[key] = new JsonArray([.. entries.Select(e => (JsonNode)e.Entry)]);
    }

    (string, JsonObject)? Property(PropertyDefinition pd, GenericContext context, bool isInterface, bool isSealed)
    {
        var name = _md.GetString(pd.Name);
        var acc = pd.GetAccessors();
        var getter = acc.Getter.IsNil ? (MethodDefinition?)null : _md.GetMethodDefinition(acc.Getter);
        var setter = acc.Setter.IsNil ? (MethodDefinition?)null : _md.GetMethodDefinition(acc.Setter);
        var get = getter is { } g ? Visibility(g.Attributes, isSealed) : null;
        var set = setter is { } s ? Visibility(s.Attributes, isSealed) : null;
        if (get is null && set is null)
        {
            return null;
        }

        var signature = pd.DecodeSignature(_sig, context);
        var attrs = ReadAttributes(pd.GetCustomAttributes());
        var o = new JsonObject
        {
            ["name"] = name,
            ["type"] = TypeNames.Format(signature.ReturnType),
        };
        if (get is not null)
        {
            o["get"] = get;
        }
        if (set is not null)
        {
            o["set"] = set;
            var setterSignature = setter!.Value.DecodeSignature(_sig, context);
            if (setterSignature.ReturnType is ModifiedRef { IsRequired: true, Modifier: NamedRef mod }
                && mod.Is("System.Runtime.CompilerServices", "IsExternalInit"))
            {
                o["init"] = true;
            }
        }

        var primary = Rank(get) >= Rank(set) ? getter!.Value : setter!.Value;
        var modifiers = MethodModifiers(primary.Attributes, isInterface);
        if (Has(attrs, RequiredMemberAttribute))
        {
            modifiers.Add("required");
        }
        AddStrings(o, "modifiers", modifiers);

        JsonArray? parameters = null;
        if (signature.ParameterTypes.Length > 0)
        {
            parameters = Parameters(getter ?? setter!.Value, signature.ParameterTypes, isExtension: false);
            o["parameters"] = parameters;
        }
        AddObsoleteAndAttributes(o, attrs, name);
        return (name + "[" + ParameterKey(parameters) + "]", o);
    }

    (string, JsonObject)? Event(EventDefinition ed, GenericContext context, bool isInterface, bool isSealed)
    {
        var acc = ed.GetAccessors();
        if (acc.Adder.IsNil)
        {
            return null;
        }
        var adder = _md.GetMethodDefinition(acc.Adder);
        var visibility = Visibility(adder.Attributes, isSealed);
        if (visibility is null)
        {
            return null;
        }
        var name = _md.GetString(ed.Name);
        var o = new JsonObject
        {
            ["name"] = name,
            ["type"] = TypeNames.Format(_sig.Decode(ed.Type, context)),
        };
        if (visibility != "public")
        {
            o["visibility"] = visibility;
        }
        AddStrings(o, "modifiers", MethodModifiers(adder.Attributes, isInterface));
        AddObsoleteAndAttributes(o, ReadAttributes(ed.GetCustomAttributes()), name);
        return (name, o);
    }

    (string, JsonObject)? Field(FieldDefinition fd, GenericContext context, bool isSealed)
    {
        var name = _md.GetString(fd.Name);
        var attributes = fd.Attributes;
        if ((attributes & FieldAttributes.RTSpecialName) != 0 || name.Contains('<'))
        {
            return null;
        }
        var visibility = (attributes & FieldAttributes.FieldAccessMask) switch
        {
            FieldAttributes.Public => "public",
            FieldAttributes.Family when !isSealed => "protected",
            FieldAttributes.FamORAssem when !isSealed => "protected internal",
            _ => null,
        };
        if (visibility is null)
        {
            return null;
        }

        var type = fd.DecodeSignature(_sig, context);
        var isVolatile = false;
        while (type is ModifiedRef m)
        {
            isVolatile |= m.Modifier is NamedRef mod && mod.Is("System.Runtime.CompilerServices", "IsVolatile");
            type = m.Inner;
        }

        var o = new JsonObject
        {
            ["name"] = name,
            ["type"] = TypeNames.Format(type),
        };
        if (visibility != "public")
        {
            o["visibility"] = visibility;
        }
        var modifiers = new List<string>();
        var isConst = (attributes & FieldAttributes.Literal) != 0;
        if (isConst)
        {
            modifiers.Add("const");
        }
        else
        {
            if ((attributes & FieldAttributes.Static) != 0)
            {
                modifiers.Add("static");
            }
            if ((attributes & FieldAttributes.InitOnly) != 0)
            {
                modifiers.Add("readonly");
            }
            if (isVolatile)
            {
                modifiers.Add("volatile");
            }
        }
        AddStrings(o, "modifiers", modifiers);
        if (isConst && !fd.GetDefaultValue().IsNil)
        {
            o["value"] = ValueLiteral(ReadConstant(fd.GetDefaultValue()), type);
        }
        AddObsoleteAndAttributes(o, ReadAttributes(fd.GetCustomAttributes()), name);
        return (name, o);
    }

    (string, JsonObject)? Method(MethodDefinition md, string name, GenericContext typeContext, bool isInterface, bool isSealed)
    {
        var visibility = Visibility(md.Attributes, isSealed);
        if (visibility is null || name == ".cctor" || name.Contains('<'))
        {
            return null;
        }
        var isConstructor = name == ".ctor";
        var genericHandles = md.GetGenericParameters().ToList();
        var context = typeContext with
        {
            MethodParameters = [.. genericHandles.Select(h => _md.GetString(_md.GetGenericParameter(h).Name))],
        };
        var signature = md.DecodeSignature(_sig, context);
        var attrs = ReadAttributes(md.GetCustomAttributes());

        var o = new JsonObject();
        if (!isConstructor)
        {
            o["name"] = name;
        }
        if (visibility != "public")
        {
            o["visibility"] = visibility;
        }
        if (!isConstructor)
        {
            AddStrings(o, "modifiers", MethodModifiers(md.Attributes, isInterface));
            o["return_type"] = TypeNames.Format(signature.ReturnType);
            if (genericHandles.Count > 0)
            {
                o["generic_parameters"] = GenericParameters(genericHandles, context);
            }
        }
        var parameters = Parameters(md, signature.ParameterTypes, Has(attrs, ExtensionAttribute));
        if (parameters.Count > 0)
        {
            o["parameters"] = parameters;
        }
        AddObsoleteAndAttributes(o, attrs, name);

        var key = name + (genericHandles.Count > 0 ? "`" + genericHandles.Count : "") + "(" + ParameterKey(parameters) + ")";
        if (name is "op_Implicit" or "op_Explicit")
        {
            key += "~" + o["return_type"];
        }
        return (key, o);
    }

    void AddEnumValues(JsonObject o, TypeDefinition td, GenericContext context)
    {
        var values = new List<(decimal Value, string Name, JsonObject Entry)>();
        foreach (var handle in td.GetFields())
        {
            var fd = _md.GetFieldDefinition(handle);
            var name = _md.GetString(fd.Name);
            if ((fd.Attributes & FieldAttributes.RTSpecialName) != 0)
            {
                o["underlying_type"] = TypeNames.Format(fd.DecodeSignature(_sig, context));
                continue;
            }
            if ((fd.Attributes & FieldAttributes.Literal) == 0 || fd.GetDefaultValue().IsNil)
            {
                continue;
            }
            var raw = ReadConstant(fd.GetDefaultValue());
            var value = Convert.ToDecimal(raw, CultureInfo.InvariantCulture);
            var entry = new JsonObject
            {
                ["name"] = name,
                ["value"] = raw is ulong u && u > long.MaxValue ? JsonValue.Create(u) : JsonValue.Create(Convert.ToInt64(raw, CultureInfo.InvariantCulture)),
            };
            var attrs = ReadAttributes(fd.GetCustomAttributes());
            AddObsoleteAndAttributes(entry, attrs, name);
            values.Add((value, name, entry));
            MemberCount++;
        }
        values.Sort((a, b) => a.Value != b.Value ? a.Value.CompareTo(b.Value) : string.CompareOrdinal(a.Name, b.Name));
        if (values.Count > 0)
        {
            o["values"] = new JsonArray([.. values.Select(v => (JsonNode)v.Entry)]);
        }
    }

    void AddDelegateSignature(JsonObject o, TypeDefinition td, GenericContext context)
    {
        foreach (var handle in td.GetMethods())
        {
            var md = _md.GetMethodDefinition(handle);
            if (_md.GetString(md.Name) != "Invoke")
            {
                continue;
            }
            var signature = md.DecodeSignature(_sig, context);
            var invoke = new JsonObject { ["return_type"] = TypeNames.Format(signature.ReturnType) };
            var parameters = Parameters(md, signature.ParameterTypes, isExtension: false);
            if (parameters.Count > 0)
            {
                invoke["parameters"] = parameters;
            }
            o["invoke"] = invoke;
            return;
        }
    }

    JsonArray Parameters(MethodDefinition md, ImmutableArray<TRef> types, bool isExtension)
    {
        var rows = new Parameter?[types.Length];
        foreach (var handle in md.GetParameters())
        {
            var p = _md.GetParameter(handle);
            if (p.SequenceNumber >= 1 && p.SequenceNumber <= types.Length)
            {
                rows[p.SequenceNumber - 1] = p;
            }
        }

        var result = new JsonArray();
        for (var i = 0; i < types.Length; i++)
        {
            var row = rows[i];
            var attrs = row is { } r ? ReadAttributes(r.GetCustomAttributes()) : [];
            var type = types[i];
            var hasInModifier = false;
            var isByRef = false;
            while (true)
            {
                if (type is ModifiedRef m)
                {
                    hasInModifier |= m.Modifier is NamedRef mod && mod.Is("System.Runtime.InteropServices", "InAttribute");
                    type = m.Inner;
                }
                else if (type is ByRefRef b && !isByRef)
                {
                    isByRef = true;
                    type = b.Element;
                }
                else
                {
                    break;
                }
            }

            var modifiers = new List<string>();
            if (i == 0 && isExtension)
            {
                modifiers.Add("this");
            }
            if (isByRef)
            {
                var flags = row?.Attributes ?? ParameterAttributes.None;
                modifiers.Add(
                    (flags & ParameterAttributes.Out) != 0 && (flags & ParameterAttributes.In) == 0 ? "out"
                    : hasInModifier || Has(attrs, IsReadOnlyAttribute) ? "in"
                    : Has(attrs, RequiresLocationAttribute) ? "ref readonly"
                    : "ref");
            }
            if (Has(attrs, ParamArrayAttribute) || Has(attrs, ParamCollectionAttribute))
            {
                modifiers.Add("params");
            }

            var name = row is { } named ? _md.GetString(named.Name) : "";
            var entry = new JsonObject
            {
                ["name"] = name.Length > 0 ? name : $"arg{i}",
                ["type"] = TypeNames.Format(type),
            };
            if (modifiers.Count > 0)
            {
                entry["modifier"] = string.Join(' ', modifiers);
            }
            if (row is { } withDefault && DefaultValue(withDefault, type, attrs) is { } value)
            {
                entry["default"] = value;
            }
            result.Add(entry);
        }
        return result;
    }

    /// <summary>The identity part of a parameter list: modifiers and types, without names or defaults.</summary>
    static string ParameterKey(JsonArray? parameters)
    {
        if (parameters is null)
        {
            return "";
        }
        var parts = parameters.Select(p =>
        {
            var o = (JsonObject)p!;
            var modifier = (string?)o["modifier"];
            var refKind = modifier?.Split(' ').FirstOrDefault(m => m is "ref" or "out" or "in");
            return (refKind is null ? "" : refKind + " ") + (string?)o["type"];
        });
        return string.Join(",", parts);
    }

    JsonArray GenericParameters(IEnumerable<GenericParameterHandle> handles, GenericContext context)
    {
        var result = new JsonArray();
        foreach (var handle in handles)
        {
            var gp = _md.GetGenericParameter(handle);
            var attributes = gp.Attributes;
            var entry = new JsonObject { ["name"] = _md.GetString(gp.Name) };
            switch (attributes & GenericParameterAttributes.VarianceMask)
            {
                case GenericParameterAttributes.Covariant:
                    entry["variance"] = "out";
                    break;
                case GenericParameterAttributes.Contravariant:
                    entry["variance"] = "in";
                    break;
            }

            var constraints = new List<string>();
            var isStruct = (attributes & GenericParameterAttributes.NotNullableValueTypeConstraint) != 0;
            if ((attributes & GenericParameterAttributes.ReferenceTypeConstraint) != 0)
            {
                constraints.Add("class");
            }
            if (isStruct)
            {
                constraints.Add(Has(ReadAttributes(gp.GetCustomAttributes()), IsUnmanagedAttribute) ? "unmanaged" : "struct");
            }
            constraints.AddRange(gp.GetConstraints()
                .Select(h => TypeNames.Format(StripModifiers(_sig.Decode(_md.GetGenericParameterConstraint(h).Type, context))))
                .Where(c => !(isStruct && c == "System.ValueType"))
                .Order(StringComparer.Ordinal));
            if ((attributes & GenericParameterAttributes.DefaultConstructorConstraint) != 0 && !isStruct)
            {
                constraints.Add("new()");
            }
            if ((attributes & GenericParameterAttributes.AllowByRefLike) != 0)
            {
                constraints.Add("allows ref struct");
            }
            if (constraints.Count > 0)
            {
                entry["constraints"] = new JsonArray([.. constraints.Select(c => (JsonNode)c)]);
            }
            result.Add(entry);
        }
        return result;
    }

    static TRef StripModifiers(TRef type)
    {
        while (type is ModifiedRef m)
        {
            type = m.Inner;
        }
        return type;
    }

    static string? Visibility(MethodAttributes attributes, bool isSealed) => (attributes & MethodAttributes.MemberAccessMask) switch
    {
        MethodAttributes.Public => "public",
        MethodAttributes.Family when !isSealed => "protected",
        MethodAttributes.FamORAssem when !isSealed => "protected internal",
        _ => null,
    };

    static int Rank(string? visibility) => visibility switch
    {
        "public" => 3,
        "protected internal" => 2,
        "protected" => 1,
        _ => 0,
    };

    static List<string> MethodModifiers(MethodAttributes a, bool isInterface)
    {
        var result = new List<string>();
        var isStatic = (a & MethodAttributes.Static) != 0;
        var isAbstract = (a & MethodAttributes.Abstract) != 0;
        var isVirtual = (a & MethodAttributes.Virtual) != 0;
        var isFinal = (a & MethodAttributes.Final) != 0;
        var isNewSlot = (a & MethodAttributes.NewSlot) != 0;
        if (isStatic)
        {
            result.Add("static");
        }
        if (isInterface)
        {
            // Instance interface members are implicitly abstract; only static abstract/virtual is news.
            if (isStatic && isAbstract)
            {
                result.Add("abstract");
            }
            else if (isStatic && isVirtual)
            {
                result.Add("virtual");
            }
            return result;
        }
        if (isAbstract)
        {
            result.Add("abstract");
        }
        else if (isVirtual && isNewSlot && !isFinal)
        {
            result.Add("virtual");
        }
        // "virtual final newslot" without override is how C# compiles an implicit interface implementation.
        if (isVirtual && !isNewSlot)
        {
            if (isFinal)
            {
                result.Add("sealed");
            }
            result.Add("override");
        }
        return result;
    }

    bool IsVisibleReference(TRef type)
    {
        if (type is not NamedRef n)
        {
            return true;
        }
        if (n.Assembly is null)
        {
            var local = _assembly.GetType(n.MetadataName, throwOnError: false);
            return local is null || IsVisible(local);
        }
        return true;
    }

    // ---- attributes ---------------------------------------------------------------------------

    List<Attr> ReadAttributes(CustomAttributeHandleCollection handles)
    {
        var result = new List<Attr>();
        foreach (var handle in handles)
        {
            var ca = _md.GetCustomAttribute(handle);
            var parent = ca.Constructor.Kind switch
            {
                HandleKind.MethodDefinition => (EntityHandle)_md.GetMethodDefinition((MethodDefinitionHandle)ca.Constructor).GetDeclaringType(),
                HandleKind.MemberReference => _md.GetMemberReference((MemberReferenceHandle)ca.Constructor).Parent,
                _ => default,
            };
            if (parent.IsNil || parent.Kind is not (HandleKind.TypeDefinition or HandleKind.TypeReference or HandleKind.TypeSpecification))
            {
                continue;
            }
            var name = _sig.Decode(parent, GenericContext.Empty) is NamedRef n ? n.DisplayName : "?";
            result.Add(new Attr(name, ca));
            if (_attributeCensus is not null)
            {
                _attributeCensus[name] = _attributeCensus.GetValueOrDefault(name) + 1;
            }
        }
        return result;
    }

    static bool Has(List<Attr> attrs, string name) => attrs.Exists(a => a.Name == name);

    void AddObsoleteAndAttributes(JsonObject o, List<Attr> attrs, string owner)
    {
        if (attrs.Find(a => a.Name == ObsoleteAttribute) is { } obsolete)
        {
            var entry = new JsonObject();
            try
            {
                var value = obsolete.Value.DecodeValue(_sig);
                if (value.FixedArguments.Length > 0 && value.FixedArguments[0].Value is string message)
                {
                    entry["message"] = message;
                }
                if (value.FixedArguments.Length > 1 && value.FixedArguments[1].Value is true)
                {
                    entry["error"] = true;
                }
                foreach (var named in value.NamedArguments)
                {
                    if (named.Name == "DiagnosticId" && named.Value is string id)
                    {
                        entry["diagnostic_id"] = id;
                    }
                }
            }
            catch (Exception e)
            {
                _diag.Degrade($"{owner}: cannot decode [Obsolete] ({e.Message})");
            }
            o["obsolete"] = entry;
        }

        var rendered = attrs
            .Where(a => ReportedAttributes.Contains(a.Name))
            .Select(a => RenderAttribute(a, owner))
            .Order(StringComparer.Ordinal)
            .ToList();
        AddStrings(o, "attributes", rendered);
    }

    string RenderAttribute(Attr attr, string owner)
    {
        var name = attr.Name.EndsWith("Attribute", StringComparison.Ordinal) ? attr.Name[..^"Attribute".Length] : attr.Name;
        CustomAttributeValue<TRef> value;
        try
        {
            value = attr.Value.DecodeValue(_sig);
        }
        catch (Exception e)
        {
            _diag.Degrade($"{owner}: cannot decode [{attr.Name}] ({e.Message})");
            return name + "(?)";
        }
        var args = value.FixedArguments.Select(a => Literal(a.Value, a.Type))
            .Concat(value.NamedArguments.Select(a => $"{a.Name} = {Literal(a.Value, a.Type)}"))
            .ToList();
        return args.Count == 0 ? name : $"{name}({string.Join(", ", args)})";
    }

    // ---- values -------------------------------------------------------------------------------

    object? ReadConstant(ConstantHandle handle)
    {
        var constant = _md.GetConstant(handle);
        var blob = _md.GetBlobReader(constant.Value);
        return constant.TypeCode switch
        {
            ConstantTypeCode.Boolean => blob.ReadBoolean(),
            ConstantTypeCode.Char => blob.ReadChar(),
            ConstantTypeCode.SByte => blob.ReadSByte(),
            ConstantTypeCode.Byte => blob.ReadByte(),
            ConstantTypeCode.Int16 => blob.ReadInt16(),
            ConstantTypeCode.UInt16 => blob.ReadUInt16(),
            ConstantTypeCode.Int32 => blob.ReadInt32(),
            ConstantTypeCode.UInt32 => blob.ReadUInt32(),
            ConstantTypeCode.Int64 => blob.ReadInt64(),
            ConstantTypeCode.UInt64 => blob.ReadUInt64(),
            ConstantTypeCode.Single => blob.ReadSingle(),
            ConstantTypeCode.Double => blob.ReadDouble(),
            ConstantTypeCode.String => blob.ReadUTF16(blob.Length),
            _ => null,
        };
    }

    string? DefaultValue(Parameter p, TRef type, List<Attr> attrs)
    {
        if ((p.Attributes & ParameterAttributes.HasDefault) != 0 && !p.GetDefaultValue().IsNil)
        {
            return ValueLiteral(ReadConstant(p.GetDefaultValue()), type);
        }
        if (attrs.Find(a => a.Name == DecimalConstantAttribute) is { } dec)
        {
            try
            {
                var args = dec.Value.DecodeValue(_sig).FixedArguments;
                var d = new decimal(
                    unchecked((int)Convert.ToUInt32(args[4].Value, CultureInfo.InvariantCulture)),
                    unchecked((int)Convert.ToUInt32(args[3].Value, CultureInfo.InvariantCulture)),
                    unchecked((int)Convert.ToUInt32(args[2].Value, CultureInfo.InvariantCulture)),
                    Convert.ToByte(args[1].Value, CultureInfo.InvariantCulture) != 0,
                    Convert.ToByte(args[0].Value, CultureInfo.InvariantCulture));
                return d.ToString(CultureInfo.InvariantCulture) + "m";
            }
            catch (Exception e)
            {
                _diag.Degrade($"cannot decode a decimal default value ({e.Message})");
                return "default";
            }
        }
        return (p.Attributes & ParameterAttributes.Optional) != 0 ? "default" : null;
    }

    /// <summary>A constant or default value as C# source, given the declared type.</summary>
    string ValueLiteral(object? raw, TRef declared)
    {
        var type = StripModifiers(declared);
        if (type is NamedRef nullable && TypeNames.IsNullable(nullable))
        {
            if (raw is null)
            {
                return "null";
            }
            type = nullable.Args[0];
        }
        if (raw is null)
        {
            return type switch
            {
                NamedRef { IsValueType: true } => "default",
                GenericParamRef => "default",
                _ => "null",
            };
        }
        return Literal(raw, type);
    }

    string Literal(object? value, TRef? type)
    {
        switch (value)
        {
            case null:
                return "null";
            case string s:
                return Quote(s);
            case char c:
                return "'" + Escape(c.ToString(), '\'') + "'";
            case bool b:
                return b ? "true" : "false";
            case TRef t:
                return $"typeof({TypeNames.Format(t)})";
            case ImmutableArray<CustomAttributeTypedArgument<TRef>> array:
                return "new[] { " + string.Join(", ", array.Select(a => Literal(a.Value, a.Type))) + " }";
            case float f:
                return float.IsFinite(f) ? f.ToString("R", CultureInfo.InvariantCulture) + "f"
                    : "float." + (float.IsNaN(f) ? "NaN" : f > 0 ? "PositiveInfinity" : "NegativeInfinity");
            case double d:
                return double.IsFinite(d) ? d.ToString("R", CultureInfo.InvariantCulture)
                    : "double." + (double.IsNaN(d) ? "NaN" : d > 0 ? "PositiveInfinity" : "NegativeInfinity");
            case sbyte or byte or short or ushort or int or uint or long or ulong:
                if (type is NamedRef n && !TypeNames.IsKeywordType(n))
                {
                    return EnumLiteral(n, value);
                }
                return Convert.ToString(value, CultureInfo.InvariantCulture)!;
            default:
                return Convert.ToString(value, CultureInfo.InvariantCulture) ?? "?";
        }
    }

    string EnumLiteral(NamedRef type, object raw)
    {
        var value = Convert.ToDecimal(raw, CultureInfo.InvariantCulture);
        var display = TypeNames.Format(type);
        var members = EnumMembers(type);
        var match = members?.Where(m => m.Value == value).Select(m => m.Name).Order(StringComparer.Ordinal).FirstOrDefault();
        if (match is not null)
        {
            return display + "." + match;
        }
        var number = value.ToString(CultureInfo.InvariantCulture);
        return $"({display}){(value < 0 ? "(" + number + ")" : number)}";
    }

    List<(string Name, decimal Value)>? EnumMembers(NamedRef type)
    {
        var key = (type.Assembly ?? "") + "|" + type.MetadataName;
        if (_enumMembers.TryGetValue(key, out var cached))
        {
            if (cached is null)
            {
                _diag.Degrade($"cannot resolve enum {type.MetadataName}; writing its values as numbers");
            }
            return cached;
        }
        List<(string, decimal)>? members = null;
        var resolved = Resolve(type);
        if (resolved is not null)
        {
            try
            {
                members = [.. resolved.GetFields(BindingFlags.Public | BindingFlags.Static)
                    .Where(f => f.IsLiteral)
                    .Select(f => (f.Name, Convert.ToDecimal(f.GetRawConstantValue(), CultureInfo.InvariantCulture)))];
            }
            catch (Exception e) when (e is FileNotFoundException or FileLoadException or TypeLoadException or BadImageFormatException)
            {
                members = null;
            }
        }
        _enumMembers[key] = members;
        if (members is null)
        {
            _diag.Degrade($"cannot resolve enum {type.MetadataName}; writing its values as numbers");
        }
        return members;
    }

    PrimitiveTypeCode EnumUnderlyingType(NamedRef type)
    {
        var resolved = Resolve(type);
        Type underlying;
        try
        {
            underlying = resolved?.GetEnumUnderlyingType()
                ?? throw new InvalidOperationException($"cannot resolve enum {type.MetadataName}");
        }
        catch (ArgumentException)
        {
            throw new InvalidOperationException($"{type.MetadataName} is not an enum");
        }
        return underlying.FullName switch
        {
            "System.Boolean" => PrimitiveTypeCode.Boolean,
            "System.Char" => PrimitiveTypeCode.Char,
            "System.SByte" => PrimitiveTypeCode.SByte,
            "System.Byte" => PrimitiveTypeCode.Byte,
            "System.Int16" => PrimitiveTypeCode.Int16,
            "System.UInt16" => PrimitiveTypeCode.UInt16,
            "System.Int32" => PrimitiveTypeCode.Int32,
            "System.UInt32" => PrimitiveTypeCode.UInt32,
            "System.Int64" => PrimitiveTypeCode.Int64,
            "System.UInt64" => PrimitiveTypeCode.UInt64,
            _ => throw new InvalidOperationException($"unexpected enum underlying type {underlying.FullName}"),
        };
    }

    /// <summary>Finds a referenced type through the MetadataLoadContext (null if it can't be loaded).</summary>
    Type? Resolve(NamedRef type)
    {
        var key = (type.Assembly ?? "") + "|" + type.MetadataName;
        if (_resolved.TryGetValue(key, out var cached))
        {
            return cached;
        }
        Type? result = null;
        try
        {
            if (type.Assembly is null)
            {
                result = _assembly.GetType(type.MetadataName, throwOnError: false)
                    ?? _mlc.CoreAssembly?.GetType(type.MetadataName, throwOnError: false);
            }
            else
            {
                result = _mlc.LoadFromAssemblyName(type.Assembly).GetType(type.MetadataName, throwOnError: false);
            }
        }
        catch (Exception e) when (e is FileNotFoundException or FileLoadException or TypeLoadException or BadImageFormatException)
        {
            result = null;
        }
        _resolved[key] = result;
        return result;
    }

    static void AddStrings(JsonObject o, string key, List<string> values)
    {
        if (values.Count > 0)
        {
            o[key] = new JsonArray([.. values.Select(v => (JsonNode)v)]);
        }
    }

    static string Quote(string s) => "\"" + Escape(s, '"') + "\"";

    static string Escape(string s, char quote)
    {
        var sb = new StringBuilder(s.Length);
        foreach (var c in s)
        {
            switch (c)
            {
                case '\\':
                    sb.Append("\\\\");
                    break;
                case '\0':
                    sb.Append("\\0");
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
                    if (c == quote)
                    {
                        sb.Append('\\').Append(c);
                    }
                    else if (char.IsControl(c) || char.IsSurrogate(c))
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
        return sb.ToString();
    }
}
