// Generates ../queries.json from RavenDB.Client (the version in QueryFixtureGen.csproj): each
// case builds a document query with the C# builder and records its RQL (ToString), and the
// URL (with the query hash) and body of the QueryCommand that would run it, or the error the
// builder throws (query and request come from two copies of the query: C#'s ToString adds
// the paging parameters each time it runs). The Rust unit tests in src/documents/session/query_fixture_tests.rs build
// the same queries. Run `dotnet run -- <output directory>` (.NET 8 SDK or later) and
// regenerate when the upstream pin moves. No server is needed.

using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Raven.Client.Documents;
using Raven.Client.Documents.Commands;
using Raven.Client.Documents.Queries;
using Raven.Client.Documents.Queries.Explanation;
using Raven.Client.Documents.Queries.Facets;
using Raven.Client.Documents.Queries.Highlighting;
using Raven.Client.Documents.Queries.Suggestions;
using Raven.Client.Documents.Session;
using Raven.Client.Http;
using Sparrow.Json;

var outDir = args.Length > 0 ? args[0] : "..";

using var store = new DocumentStore { Urls = new[] { "http://127.0.0.1:8080" }, Database = "db" };
store.Conventions.UseHttpCompression = false;
store.Initialize();

using var ctx = JsonOperationContext.ShortTermSingleUse();
var node = new ServerNode { Url = "http://127.0.0.1:8080", Database = "db" };
var results = new JsonObject();

async Task Record(string name, Func<IAsyncDocumentSession, object> build)
{
    var entry = new JsonObject();
    try
    {
        // ToString adds the paging parameters to the query each time it runs, so the RQL and
        // the request come from two copies of the query.
        using var textSession = store.OpenAsyncSession();
        var rql = build(textSession).ToString();
        using var session = store.OpenAsyncSession();
        var query = build(session);
        var indexQuery = ((dynamic)query).GetIndexQuery();
        var command = new QueryCommand((InMemoryDocumentSessionOperations)session, (IndexQuery)indexQuery);
        var request = command.CreateRequest(ctx, node, out var url);
        entry["rql"] = rql;
        entry["url"] = url;
        entry["body"] = await request.Content!.ReadAsStringAsync();
    }
    catch (Exception e)
    {
        while (e is Microsoft.CSharp.RuntimeBinder.RuntimeBinderException == false && e.InnerException != null && e is System.Reflection.TargetInvocationException)
            e = e.InnerException;
        entry = new JsonObject { ["error"] = e.Message };
    }
    results[name] = entry;
}

IAsyncDocumentQuery<User> Users(IAsyncDocumentSession s) => s.Advanced.AsyncDocumentQuery<User>();

// ---- from ----------------------------------------------------------------------------
await Record("collection", s => Users(s));
await Record("index", s => s.Advanced.AsyncDocumentQuery<User>("UsersByName"));
await Record("explicit_collection", s => s.Advanced.AsyncDocumentQuery<User>(collectionName: "People"));
await Record("index_and_collection", s => s.Advanced.AsyncDocumentQuery<User>("UsersByName", "People"));
await Record("dynamic_all_docs", s => s.Advanced.AsyncDocumentQuery<object>());

// ---- where ---------------------------------------------------------------------------
await Record("where_equals_string", s => Users(s).WhereEquals("Name", "John"));
await Record("where_equals_int", s => Users(s).WhereEquals("Age", 30));
await Record("where_equals_long", s => Users(s).WhereEquals("Age", 3000000000L));
await Record("where_equals_double", s => Users(s).WhereEquals("Score", 1.5));
await Record("where_equals_float", s => Users(s).WhereEquals("Score", 0.1f));
await Record("where_equals_large_double", s => Users(s).WhereEquals("Score", 1e20));
await Record("where_equals_small_double", s => Users(s).WhereEquals("Score", 1e-7));
await Record("where_equals_bool", s => Users(s).WhereEquals("Active", true));
await Record("where_equals_null", s => Users(s).WhereEquals("Name", (object)null));
await Record("where_equals_exact", s => Users(s).WhereEquals("Name", "John", exact: true));
await Record("where_equals_id", s => Users(s).WhereEquals("Id", "users/1"));
await Record("where_equals_nested", s => Users(s).WhereEquals("Address.City", "London"));
await Record("where_equals_escaped", s => Users(s).WhereEquals("First Name", "John"));
await Record("where_equals_keyword", s => Users(s).WhereEquals("Select", "x"));
await Record("where_equals_string_array", s => Users(s).WhereEquals("Tags", new[] { "a", "b" }));
await Record("where_equals_cmpxchg", s => Users(s).WhereEquals("Name", CmpXchg.Value("names/john")));
await Record("where_not_equals", s => Users(s).WhereNotEquals("Name", "John"));
await Record("where_not_equals_exact", s => Users(s).WhereNotEquals("Name", "John", exact: true));
await Record("where_in", s => Users(s).WhereIn("Age", new object[] { 1, 2, 3 }));
await Record("where_in_exact", s => Users(s).WhereIn("Name", new[] { "a", "b" }, exact: true));
await Record("where_starts_with", s => Users(s).WhereStartsWith("Name", "J"));
await Record("where_ends_with", s => Users(s).WhereEndsWith("Name", "n"));
await Record("where_starts_with_exact", s => Users(s).WhereStartsWith("Name", "J", exact: true));
await Record("where_between", s => Users(s).WhereBetween("Age", 18, 65));
await Record("where_between_open_start", s => Users(s).WhereBetween("Age", null, 65));
await Record("where_between_open_end", s => Users(s).WhereBetween("Age", 18, null));
await Record("where_greater_than", s => Users(s).WhereGreaterThan("Age", 18));
await Record("where_greater_than_or_equal", s => Users(s).WhereGreaterThanOrEqual("Age", 18));
await Record("where_less_than", s => Users(s).WhereLessThan("Age", 18));
await Record("where_less_than_or_equal", s => Users(s).WhereLessThanOrEqual("Age", 18));
await Record("where_greater_than_null", s => Users(s).WhereGreaterThan("Age", null));
await Record("where_less_than_null", s => Users(s).WhereLessThan("Age", null));
await Record("where_exists", s => Users(s).WhereExists("Address"));
await Record("where_regex", s => Users(s).WhereRegex("Name", "^J.*"));
await Record("where_lucene", s => Users(s).WhereLucene("Name", "Jo*"));
await Record("where_lucene_exact", s => Users(s).WhereLucene("Name", "Jo*", exact: true));
await Record("contains_any", s => Users(s).ContainsAny("Tags", new[] { "a", "b" }));
await Record("contains_all", s => Users(s).ContainsAll("Tags", new[] { "a", "b" }));
await Record("contains_any_empty", s => Users(s).ContainsAny("Tags", Array.Empty<string>()));
await Record("where_in_empty", s => Users(s).WhereIn("Tags", Array.Empty<object>()));

// ---- search, operators and subclauses -------------------------------------------------
await Record("search", s => Users(s).Search("Name", "John Jane"));
await Record("search_and", s => Users(s).Search("Name", "John Jane", SearchOperator.And));
await Record("search_boost", s => Users(s).Search("Name", "John").Boost(2).Search("Tags", "x"));
await Record("and_or_not", s => Users(s).WhereEquals("Name", "A").AndAlso().Not.WhereEquals("Age", 1).OrElse().WhereExists("Tags"));
await Record("subclauses", s => Users(s).OpenSubclause().WhereEquals("Name", "A").OrElse().WhereEquals("Name", "B").CloseSubclause().AndAlso().WhereGreaterThan("Age", 18));
await Record("not_subclause", s => Users(s).Not.OpenSubclause().WhereEquals("Name", "A").CloseSubclause());
await Record("not_first", s => Users(s).Not.WhereEquals("Name", "A"));
await Record("boost_subclause", s => Users(s).OpenSubclause().WhereEquals("Name", "A").CloseSubclause().Boost(3));
await Record("and_also_wrapping", s => Users(s).WhereEquals("Name", "A").OrElse().WhereEquals("Name", "B").AndAlso(wrapPreviousQueryClauses: true).WhereEquals("Age", 1));
await Record("default_operator_or", s => Users(s).UsingDefaultOperator(QueryOperator.Or).WhereEquals("Name", "A").WhereEquals("Name", "B"));
await Record("default_operator_and", s => Users(s).WhereEquals("Name", "A").WhereEquals("Age", 3));
await Record("fuzzy", s => Users(s).WhereEquals("Name", "Jon").Fuzzy(0.5m));
await Record("proximity", s => Users(s).Search("Name", "John Smith").Proximity(2));
await Record("intersect", s => Users(s).WhereEquals("Name", "A").Intersect().WhereEquals("Age", 1));
await Record("add_parameter", s => Users(s).WhereLucene("Name", "$p").AddParameter("p", "x"));

// ---- order by, paging, distinct ------------------------------------------------------
await Record("order_by", s => Users(s).OrderBy("Name"));
await Record("order_by_long", s => Users(s).OrderBy("Age", OrderingType.Long));
await Record("order_by_double_descending", s => Users(s).OrderByDescending("Score", OrderingType.Double));
await Record("order_by_alphanumeric", s => Users(s).OrderBy("Name", OrderingType.AlphaNumeric));
await Record("order_by_sorter", s => Users(s).OrderBy("Name", "MySorter"));
await Record("order_by_descending_sorter", s => Users(s).OrderByDescending("Name", "MySorter"));
await Record("order_by_score", s => Users(s).OrderByScore().OrderByScoreDescending());
await Record("order_by_id", s => Users(s).OrderBy("Id"));
await Record("random_ordering", s => Users(s).RandomOrdering());
await Record("random_ordering_seed", s => Users(s).RandomOrdering("it's"));
await Record("where_order_by", s => Users(s).WhereGreaterThan("Age", 1).OrderBy("Name").OrderByDescending("Age", OrderingType.Long));
await Record("skip_take", s => Users(s).Skip(10).Take(5));
await Record("take", s => Users(s).Take(5));
await Record("skip", s => Users(s).Skip(5));
await Record("distinct", s => Users(s).Distinct());

// ---- projections -----------------------------------------------------------------------
await Record("select_fields", s => Users(s).SelectFields<NameAndAge>("Name", "Age"));
await Record("select_fields_id", s => Users(s).SelectFields<NameAndAge>("Id", "Name"));
await Record("distinct_select_fields", s => Users(s).Distinct().SelectFields<NameAndAge>("Name"));
await Record("select_fields_behavior", s => Users(s).SelectFields<NameAndAge>(ProjectionBehavior.FromDocumentOrThrow, "Name"));
await Record("select_fields_query_data", s => Users(s).SelectFields<NameAndAge>(new QueryData(new[] { "Name", "Address.City" }, new[] { "Name", "City" })));
await Record("select_fields_query_data_behavior", s => Users(s).SelectFields<NameAndAge>(new QueryData(new[] { "Name" }, new[] { "Name" }) { ProjectionBehavior = ProjectionBehavior.FromIndex }));
await Record("select_custom_function", s => Users(s).SelectFields<NameAndAge>(QueryData.CustomFunction("u", "{ Name: u.Name }")));
await Record("project_into", s => Users(s).SelectFields<NameAndAge>());
await Record("project_into_twice", s => Users(s).SelectFields<NameAndAge>().SelectFields<NameAndAge>());
await Record("where_select_order", s => Users(s).WhereEquals("Name", "A").OrderBy("Age", OrderingType.Long).SelectFields<NameAndAge>("Name", "Age"));

// ---- includes and outputs --------------------------------------------------------------
await Record("include", s => Users(s).Include("FriendId"));
await Record("include_nested", s => Users(s).Include("Address.CityId"));
await Record("include_quoted", s => Users(s).Include("Friends[].Id"));
await Record("include_two", s => Users(s).Include("FriendId").Include("Address.CityId"));
await Record("statistics_wait", s => Users(s).Statistics(out _).WaitForNonStaleResults(TimeSpan.FromSeconds(15)));
await Record("wait_default", s => Users(s).WaitForNonStaleResults());
await Record("no_tracking_no_caching", s => Users(s).NoTracking().NoCaching());
await Record("highlight", s => Users(s).Search("Name", "John").Highlight("Name", 128, 2, out Highlightings _));
await Record("highlight_options", s => Users(s).Search("Name", "John").Highlight("Name", 128, 2,
    new HighlightingOptions { GroupKey = "Name", PreTags = new[] { "<b>" }, PostTags = new[] { "</b>" } }, out Highlightings _));
await Record("explanations", s => Users(s).Search("Name", "John").IncludeExplanations(out _));
await Record("explanations_options", s => Users(s).Search("Name", "John").IncludeExplanations(new ExplanationOptions { GroupKey = "Name" }, out _));
await Record("timings", s => Users(s).Timings(out _));
await Record("include_highlight_timings", s => Users(s).Include("FriendId").Search("Name", "x").Highlight("Name", 50, 1, out Highlightings _).Timings(out _));

// ---- group by and filter ---------------------------------------------------------------
await Record("group_by_count", s => Users(s).GroupBy("Address.City").SelectKey().SelectCount());
await Record("group_by_key_projected", s => Users(s).GroupBy("Address.City").SelectKey("Address.City", "City").SelectCount("Total"));
await Record("group_by_sum", s => Users(s).GroupBy("Name").SelectKey().SelectSum(new GroupByField { FieldName = "Age" }));
await Record("group_by_sum_projected", s => Users(s).GroupBy("Name").SelectKey().SelectSum(new GroupByField { FieldName = "Age", ProjectedName = "TotalAge" }, new GroupByField { FieldName = "Score" }));
await Record("group_by_array", s => Users(s).GroupBy(("Tags", GroupByMethod.Array)).SelectKey().SelectCount());
await Record("group_by_multiple", s => Users(s).GroupBy("Name", "Age").SelectKey("Name").SelectKey("Age").SelectCount());
await Record("group_by_where_order", s => Users(s).GroupBy("Name").SelectKey().SelectCount().WhereGreaterThan("Count", 1).OrderByDescending("Count", OrderingType.Long));
await Record("group_by_index", s => s.Advanced.AsyncDocumentQuery<User>("UsersByName").GroupBy("Name"));
await Record("filter", s => Users(s).WhereEquals("Name", "A").Filter(f => f.Equals("Age", 30)));
await Record("filter_limit", s => Users(s).Filter(f => f.GreaterThan("Age", 18).AndAlso().LessThan("Age", 65), 10));
await Record("filter_not_or", s => Users(s).Filter(f => f.Not().Equals("Age", 1).OrElse().OpenSubclause().Equals("Name", "x").CloseSubclause()));

// ---- raw queries -----------------------------------------------------------------------
await Record("raw_query", s => s.Advanced.AsyncRawQuery<User>("from Users where Age > $age").AddParameter("age", 18));
await Record("raw_query_paging", s => s.Advanced.AsyncRawQuery<User>("from Users").Skip(1).Take(2));
await Record("raw_query_wait", s => s.Advanced.AsyncRawQuery<User>("from Users").WaitForNonStaleResults(TimeSpan.FromSeconds(3)).Projection(ProjectionBehavior.FromIndex));

// ---- facets and suggestions ---------------------------------------------------------------
// The aggregation and suggestion queries run the document query they were made from, so the
// cases record that query.
IAsyncDocumentQuery<User> Facets(IAsyncDocumentSession s, Action<IAsyncDocumentQuery<User>> build)
{
    var q = Users(s);
    build(q);
    return q;
}

await Record("facet_by_field", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region"))));
await Record("facet_display_name", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region").WithDisplayName("Area"))));
await Record("facet_display_name_same", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region").WithDisplayName("Region"))));
await Record("facet_display_name_escaped", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region").WithDisplayName("The Area"))));
await Record("facet_keyword_field", s => Facets(s, q => q.AggregateBy(f => f.ByField("Order"))));
await Record("facet_escaped_field", s => Facets(s, q => q.AggregateBy(f => f.ByField("First Name"))));
await Record("facet_all_results", s => Facets(s, q => q.AggregateBy(f => f.AllResults())));
await Record("facet_options", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region").WithOptions(new FacetOptions
{
    TermSortMode = FacetTermSortMode.CountDesc,
    Start = 1,
    PageSize = 5,
    IncludeRemainingTerms = true,
}))));
await Record("facet_default_options", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region").WithOptions(new FacetOptions()))));
await Record("facet_aggregations", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region")
    .SumOn(x => x.Age).MinOn(x => x.Age).MaxOn(x => x.Score, "MaxScore").AverageOn(x => x.Score))));
await Record("facet_aggregations_grouped", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region")
    .SumOn(x => x.Age).MinOn(x => x.Age).SumOn(x => x.Score).SumOn(x => x.Age))));
await Record("facet_aggregation_keyword_name", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region").SumOn(x => x.Age, "Order"))));
await Record("facet_all_results_aggregation", s => Facets(s, q => q.AggregateBy(f => f.AllResults().SumOn(x => x.Age))));
await Record("facet_ranges", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(
    x => x.Age < 18,
    x => x.Age >= 18 && x.Age < 65,
    x => x.Age >= 65))));
await Record("facet_ranges_between", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(x => x.Age >= 18 && x.Age <= 65))));
await Record("facet_ranges_reversed", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(x => x.Age < 65 && x.Age > 18))));
await Record("facet_ranges_inclusive_mixed", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(x => x.Age > 18 && x.Age <= 65, x => x.Age <= 18))));
await Record("facet_ranges_double", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(x => x.Score > 1.5, x => x.Score <= 1.5))));
await Record("facet_ranges_display_aggregation", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(x => x.Age < 18, x => x.Age >= 18)
    .WithDisplayName("Ages").SumOn(x => x.Score).AverageOn(x => x.Score, "AvgScore"))));
await Record("facet_ranges_invalid", s => Facets(s, q => q.AggregateBy(f => f.ByRanges(x => x.Age > 65 && x.Age < 18))));
await Record("facet_range_strings", s => Facets(s, q => q.AggregateBy(new RangeFacet { Ranges = { "Age < 18", "Age >= 18" }, DisplayFieldName = "Ages" })));
await Record("facet_object", s => Facets(s, q => q.AggregateBy(new Facet
{
    FieldName = "Region",
    DisplayFieldName = "R",
    Options = new FacetOptions { TermSortMode = FacetTermSortMode.ValueDesc },
})));
await Record("facet_object_keyword", s => Facets(s, q => q.AggregateBy(new Facet { FieldName = "Order" })));
await Record("facet_object_aggregations", s => Facets(s, q =>
{
    var facet = new Facet { FieldName = "Region" };
    facet.Aggregations[FacetAggregation.Max] = new HashSet<FacetAggregationField> { new FacetAggregationField { Name = "Age", DisplayName = "Oldest" } };
    facet.Aggregations[FacetAggregation.Min] = new HashSet<FacetAggregationField> { new FacetAggregationField { Name = "Age" } };
    q.AggregateBy(facet);
}));
await Record("facet_multiple", s => Facets(s, q => q.AggregateBy(f => f.ByField("Region")).AndAggregateBy(f => f.ByRanges(x => x.Age < 18)).AndAggregateBy(new Facet { FieldName = "Tags" })));
await Record("facet_list", s => Facets(s, q => q.AggregateBy(new FacetBase[] { new Facet { FieldName = "Region" }, new RangeFacet { Ranges = { "Age < 1" } } })));
await Record("facet_using_setup", s => Facets(s, q => q.AggregateUsing("facets/1")));
await Record("facet_using_setup_and_facet", s => Facets(s, q => q.AggregateUsing("facets/1").AndAggregateBy(f => f.ByField("Region"))));
await Record("facet_where", s => Facets(s, q => q.WhereEquals("Name", "A").AggregateBy(f => f.ByField("Region"))));
await Record("facet_index", s =>
{
    var q = s.Advanced.AsyncDocumentQuery<User>("UsersByRegion");
    q.AggregateBy(f => f.ByField("Region"));
    return q;
});
await Record("facet_after_select", s =>
{
    var q = Users(s).SelectFields<NameAndAge>("Name");
    q.AggregateBy(f => f.ByField("Region"));
    return q;
});
await Record("facet_after_distinct", s => Facets(s, q => q.Distinct().AggregateBy(f => f.ByField("Region"))));
await Record("facet_raw", s => s.Advanced.AsyncRawQuery<User>("from Users select facet(Region)").WaitForNonStaleResults());

await Record("suggest_term", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon"))));
await Record("suggest_terms", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", new[] { "jhon", "jon" }))));
await Record("suggest_display_name", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon").WithDisplayName("NameSuggestions"))));
await Record("suggest_display_name_escaped", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon").WithDisplayName("Name Suggestions"))));
await Record("suggest_display_name_same", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon").WithDisplayName("Name"))));
await Record("suggest_options", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon").WithOptions(new SuggestionOptions
{
    Accuracy = 0.4f,
    PageSize = 20,
    Distance = StringDistanceTypes.JaroWinkler,
    SortMode = SuggestionSortMode.Popularity,
}))));
await Record("suggest_default_options", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon").WithOptions(new SuggestionOptions()))));
await Record("suggest_options_nulls", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon").WithOptions(new SuggestionOptions
{
    Distance = null,
    Accuracy = null,
    SortMode = SuggestionSortMode.None,
}))));
await Record("suggest_object", s => Facets(s, q => q.SuggestUsing(new SuggestionWithTerm("Name") { Term = "jhon", DisplayField = "Names" })));
await Record("suggest_object_terms", s => Facets(s, q => q.SuggestUsing(new SuggestionWithTerms("Name") { Terms = new[] { "a", "b" }, Options = new SuggestionOptions { PageSize = 3 } })));
await Record("suggest_multiple", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon")).AndSuggestUsing(b => b.ByField("Tags", "x"))));
await Record("suggest_index", s =>
{
    var q = s.Advanced.AsyncDocumentQuery<User>("UsersByName");
    q.SuggestUsing(b => b.ByField("Name", "jhon"));
    return q;
});
await Record("suggest_after_where", s => Facets(s, q => q.WhereEquals("Name", "a").SuggestUsing(b => b.ByField("Name", "jhon"))));
await Record("suggest_same_field", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", "jhon")).AndSuggestUsing(b => b.ByField("Name", "x"))));
await Record("suggest_after_select", s =>
{
    var q = Users(s).SelectFields<NameAndAge>("Name");
    q.SuggestUsing(b => b.ByField("Name", "jhon"));
    return q;
});
await Record("suggest_after_order_by", s => Facets(s, q => q.OrderBy("Name").SuggestUsing(b => b.ByField("Name", "jhon"))));
await Record("suggest_empty_terms", s => Facets(s, q => q.SuggestUsing(b => b.ByField("Name", Array.Empty<string>()))));

// ---- builder errors ----------------------------------------------------------------------
await Record("error_and_after_or", s => Users(s).WhereEquals("Name", "A").OrElse().AndAlso());
await Record("error_or_first", s => Users(s).OrElse());
await Record("error_double_distinct", s => Users(s).Distinct().Distinct());
await Record("error_unclosed_subclause", s => Users(s).OpenSubclause().WhereEquals("Name", "A"));
await Record("error_parameter_twice", s => Users(s).AddParameter("p", 1).AddParameter("p", 2));
await Record("error_random_seed_empty", s => Users(s).RandomOrdering(""));
await Record("error_boost_negative", s => Users(s).WhereEquals("Name", "A").Boost(-1));
await Record("error_proximity_not_search", s => Users(s).WhereEquals("Name", "A").Proximity(1));
await Record("error_fuzzy_not_equals", s => Users(s).Search("Name", "A").Fuzzy(0.5m));
await Record("error_filter_limit_zero", s => Users(s).Filter(f => f.Equals("Age", 1), 0));

var jsonOptions = new JsonSerializerOptions
{
    WriteIndented = true,
    Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
};
File.WriteAllText(Path.Combine(outDir, "queries.json"),
    results.ToJsonString(jsonOptions).Replace("\r\n", "\n") + "\n", new UTF8Encoding(false));
Console.WriteLine($"wrote {results.Count} cases");

public class User
{
    public string Id { get; set; }
    public string Name { get; set; }
    public int Age { get; set; }
    public double Score { get; set; }
    public bool Active { get; set; }
    public string[] Tags { get; set; }
    public Address Address { get; set; }
    public string FriendId { get; set; }
}

public class Address
{
    public string City { get; set; }
    public string CityId { get; set; }
}

public class NameAndAge
{
    public string Name { get; set; }
    public int Age { get; set; }
}
