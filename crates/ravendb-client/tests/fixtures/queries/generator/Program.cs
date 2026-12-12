// Generates ../queries.json and ../vector_quantizer.json from RavenDB.Client (the version in
// QueryFixtureGen.csproj): each query case builds a document query with the C# builder and
// records its RQL (ToString), and the URL (with the query hash) and body of the QueryCommand
// that would run it, or the error the builder throws (query and request come from two copies
// of the query: C#'s ToString adds the paging parameters each time it runs). The Rust unit
// tests in src/documents/session/query_fixture_tests.rs (and query_fixture_tests_7_2.rs for
// the 7.2-only cases) build the same queries; vector_quantizer.json holds VectorQuantizer's
// output for a few embeddings. Run `dotnet run -- <output directory>` (.NET 8 SDK or later) and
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
using Raven.Client.Documents.Queries.TimeSeries;
using Raven.Client.Documents.Operations.TimeSeries;
using Sparrow;
using Raven.Client.Documents.Queries.MoreLikeThis;
using Raven.Client.Documents.Queries.Spatial;
using Raven.Client.Documents.Indexes.Spatial;
using Raven.Client.Documents.Queries.Suggestions;
using Raven.Client.Documents.Queries.Vector;
using Raven.Client.Documents.Indexes.Vector;
using Raven.Client.Documents.Session;
using Raven.Client.Documents.Session.Loaders;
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
// C#'s document query takes include paths only; the include builder for counters, time series,
// revisions and compare exchange values comes through LINQ.
IAsyncDocumentQuery<User> Inc(IAsyncDocumentSession s, Action<IQueryIncludeBuilder<User>> includes) =>
    s.Query<User>().Include(includes).ToAsyncDocumentQuery();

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
await Record("select_time_series_raw", s => Users(s).SelectTimeSeries(b => b.Raw<TimeSeriesRawResult>("from Heartrate")));
await Record("select_time_series_aggregation", s => Users(s).WhereEquals("Name", "A").SelectTimeSeries(b => b.Raw<TimeSeriesAggregationResult>(
    "from Heartrate between '2024-01-01' and '2024-02-01' group by '1 day' select max(), min()")));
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

// ---- includes of counters, time series, revisions and compare exchange values ------------
await Record("include_builder_documents", s => Inc(s, b => b.IncludeDocuments("FriendId")));
await Record("include_counter", s => Inc(s, b => b.IncludeCounter("likes")));
await Record("include_counters", s => Inc(s, b => b.IncludeCounters(new[] { "likes", "dislikes" })));
await Record("include_all_counters", s => Inc(s, b => b.IncludeAllCounters()));
await Record("include_time_series_range", s => Inc(s, b => b.IncludeTimeSeries("Heartrate",
    new DateTime(2024, 1, 2, 3, 4, 5, DateTimeKind.Utc), new DateTime(2024, 2, 3, 0, 0, 0, DateTimeKind.Utc))));
await Record("include_time_series_all", s => Inc(s, b => b.IncludeTimeSeries("Heartrate")));
await Record("include_time_series_last_time", s => Inc(s, b => b.IncludeTimeSeries("Heartrate", TimeSeriesRangeType.Last, TimeValue.FromMinutes(10))));
await Record("include_time_series_last_count", s => Inc(s, b => b.IncludeTimeSeries("Heartrate", TimeSeriesRangeType.Last, 5)));
await Record("include_revisions_before", s => Inc(s, b => b.IncludeRevisions(new DateTime(2024, 1, 2, 3, 4, 5, DateTimeKind.Utc))));
await Record("include_revisions_path", s => Inc(s, b => b.IncludeRevisions(u => u.FriendId)));
await Record("include_compare_exchange_value", s => Inc(s, b => b.IncludeCompareExchangeValue("FriendId")));
await Record("include_mixed", s => Inc(s, b => b.IncludeDocuments("FriendId").IncludeCounter("likes").IncludeCompareExchangeValue("Name")).Timings(out _));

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

// ---- spatial and more like this ------------------------------------------------------
IAsyncDocumentQuery<User> Indexed(IAsyncDocumentSession s) => s.Advanced.AsyncDocumentQuery<User>("Users/ByLocation");
const string Polygon = "POLYGON((-80 30, -80 35, -85 35, -85 30, -80 30))";
await Record("spatial_within_radius", s => Indexed(s).Spatial("Location", f => f.WithinRadius(10, 32.1, -85.4)));
await Record("spatial_within_radius_km", s => Indexed(s).Spatial("Location", f => f.WithinRadius(10, 32.1, -85.4, SpatialUnits.Kilometers)));
await Record("spatial_within_radius_miles_error", s => Indexed(s).Spatial("Location", f => f.WithinRadius(2.5, 32.1, -85.4, SpatialUnits.Miles, 0.05)));
await Record("spatial_relates_within", s => Indexed(s).Spatial("Location", f => f.RelatesToShape(Polygon, SpatialRelation.Within)));
await Record("spatial_relates_contains", s => Indexed(s).Spatial("Location", f => f.RelatesToShape(Polygon, SpatialRelation.Contains)));
await Record("spatial_relates_disjoint", s => Indexed(s).Spatial("Location", f => f.RelatesToShape(Polygon, SpatialRelation.Disjoint)));
await Record("spatial_relates_intersects_units", s => Indexed(s).Spatial("Location", f => f.RelatesToShape("CIRCLE(32.1 -85.4 d=10)", SpatialRelation.Intersects, SpatialUnits.Miles, 0.1)));
await Record("spatial_intersects", s => Indexed(s).Spatial("Location", f => f.Intersects(Polygon)));
await Record("spatial_contains_units", s => Indexed(s).Spatial("Location", f => f.Contains(Polygon, SpatialUnits.Kilometers)));
await Record("spatial_disjoint_error", s => Indexed(s).Spatial("Location", f => f.Disjoint(Polygon, 0.3)));
await Record("spatial_within", s => Indexed(s).Spatial("Location", f => f.Within(Polygon)));
await Record("spatial_within_units_error", s => Indexed(s).Spatial("Location", f => f.Within(Polygon, SpatialUnits.Miles, 0.2)));
await Record("spatial_dynamic_point", s => Users(s).Spatial(new PointField("Latitude", "Longitude"), f => f.WithinRadius(10, 32.1, -85.4)));
await Record("spatial_dynamic_wkt", s => Users(s).Spatial(new WktField("Shape"), f => f.Intersects(Polygon)));
await Record("spatial_dynamic_static_index", s => Indexed(s).Spatial(new PointField("Latitude", "Longitude"), f => f.WithinRadius(10, 32.1, -85.4)));
await Record("within_radius_of", s => Indexed(s).WithinRadiusOf("Location", 10, 32.1, -85.4));
await Record("within_radius_of_units_error", s => Indexed(s).WithinRadiusOf("Location", 10, 32.1, -85.4, SpatialUnits.Kilometers, 0.01));
await Record("relates_to_shape", s => Indexed(s).RelatesToShape("Location", Polygon, SpatialRelation.Within));
await Record("relates_to_shape_units_error", s => Indexed(s).RelatesToShape("Location", Polygon, SpatialRelation.Intersects, SpatialUnits.Miles, 0.05));
await Record("spatial_and_where", s => Indexed(s).WhereEquals("Name", "A").WithinRadiusOf("Location", 10, 32.1, -85.4).OrElse().RelatesToShape("Location", Polygon, SpatialRelation.Disjoint));
await Record("spatial_not", s => Indexed(s).Not.WithinRadiusOf("Location", 10, 32.1, -85.4));
await Record("spatial_dynamic_not", s => Users(s).Not.Spatial(new PointField("Latitude", "Longitude"), f => f.WithinRadius(10, 32.1, -85.4)));
await Record("order_by_distance", s => Indexed(s).OrderByDistance("Location", 32.1, -85.4));
await Record("order_by_distance_round", s => Indexed(s).OrderByDistance("Location", 32.1, -85.4, 0.5));
await Record("order_by_distance_wkt", s => Indexed(s).OrderByDistance("Location", "POINT(-85.4 32.1)"));
await Record("order_by_distance_wkt_round", s => Indexed(s).OrderByDistance("Location", "POINT(-85.4 32.1)", 2));
await Record("order_by_distance_descending", s => Indexed(s).OrderByDistanceDescending("Location", 32.1, -85.4));
await Record("order_by_distance_descending_round", s => Indexed(s).OrderByDistanceDescending("Location", 32.1, -85.4, 0.5));
await Record("order_by_distance_descending_wkt", s => Indexed(s).OrderByDistanceDescending("Location", "POINT(-85.4 32.1)"));
await Record("order_by_distance_descending_wkt_round", s => Indexed(s).OrderByDistanceDescending("Location", "POINT(-85.4 32.1)", 2));
await Record("order_by_distance_dynamic_point", s => Users(s).OrderByDistance(new PointField("Latitude", "Longitude"), 32.1, -85.4));
await Record("order_by_distance_dynamic_point_round", s => Users(s).OrderByDistance(new PointField("Latitude", "Longitude").RoundTo(100), 32.1, -85.4));
await Record("order_by_distance_dynamic_wkt", s => Users(s).OrderByDistance(new WktField("Shape"), "POINT(-85.4 32.1)"));
await Record("order_by_distance_dynamic_wkt_round", s => Users(s).OrderByDistance(new WktField("Shape").RoundTo(0.5), "POINT(-85.4 32.1)"));
await Record("order_by_distance_descending_dynamic_point", s => Users(s).OrderByDistanceDescending(new PointField("Latitude", "Longitude").RoundTo(10), 32.1, -85.4));
await Record("order_by_distance_descending_dynamic_wkt", s => Users(s).OrderByDistanceDescending(new WktField("Shape"), "POINT(-85.4 32.1)"));
await Record("order_by_distance_dynamic_static_index", s => Indexed(s).OrderByDistance(new PointField("Latitude", "Longitude"), 32.1, -85.4));
await Record("spatial_where_order", s => Indexed(s).WithinRadiusOf("Location", 10, 32.1, -85.4).OrderByDistance("Location", 32.1, -85.4).Take(5));
IAsyncDocumentQuery<User> Articles(IAsyncDocumentSession s) => s.Advanced.AsyncDocumentQuery<User>("Articles/ByBody");
await Record("mlt_using_document_query", s => Articles(s).MoreLikeThis(b => b.UsingDocument(x => x.WhereEquals("id()", "articles/1"))));
await Record("mlt_using_document_query_options", s => Articles(s).MoreLikeThis(b => b.UsingDocument(x => x.WhereEquals("id()", "articles/1"))
    .WithOptions(new MoreLikeThisOptions { Fields = new[] { "Body" }, MinimumTermFrequency = 1, MinimumDocumentFrequency = 1 })));
await Record("mlt_using_document_query_two_clauses", s => Articles(s).MoreLikeThis(b => b.UsingDocument(x => x.WhereEquals("Category", "x").OrElse().WhereStartsWith("Name", "A"))));
await Record("mlt_using_json", s => Articles(s).MoreLikeThis(b => b.UsingDocument("{ \"Body\": \"Isn't it nice to have\" }")));
await Record("mlt_using_json_options", s => Articles(s).MoreLikeThis(b => b.UsingDocument("{ \"Body\": \"x\" }").WithOptions(new MoreLikeThisOptions
{
    MinimumTermFrequency = 2, MaximumQueryTerms = 10, MaximumNumberOfTokensParsed = 100, MinimumWordLength = 3, MaximumWordLength = 20,
    MinimumDocumentFrequency = 1, MaximumDocumentFrequency = 1000, MaximumDocumentFrequencyPercentage = 50, Boost = true, BoostFactor = 1.5f,
    StopWordsDocumentId = "Config/Stopwords", Fields = new[] { "Body", "Title" },
})));
await Record("mlt_using_any_document", s => Articles(s).MoreLikeThis(b => b.UsingAnyDocument()));
await Record("mlt_using_any_document_options", s => Articles(s).MoreLikeThis(b => b.UsingAnyDocument().WithOptions(new MoreLikeThisOptions { StopWordsDocumentId = "Config/Stopwords" })));
await Record("mlt_base_document", s => Articles(s).MoreLikeThis(new MoreLikeThisUsingDocument("{}") { Options = new MoreLikeThisOptions { Boost = false } }));
await Record("mlt_base_any_document", s => Articles(s).MoreLikeThis(new MoreLikeThisUsingAnyDocument()));
await Record("mlt_and_where", s => Articles(s).MoreLikeThis(b => b.UsingDocument(x => x.WhereEquals("id()", "articles/1"))).AndAlso().WhereEquals("Category", "news"));
await Record("mlt_implicit_operator", s => Articles(s).MoreLikeThis(b => b.UsingDocument(x => x.WhereEquals("id()", "articles/1"))).WhereEquals("Category", "news"));
await Record("where_then_mlt", s => Articles(s).WhereEquals("Category", "news").MoreLikeThis(b => b.UsingDocument("{}")));
await Record("mlt_not_where_or", s => Articles(s).Not.WhereEquals("Category", "old").OrElse().MoreLikeThis(b => b.UsingDocument(x => x.WhereEquals("id()", "articles/1"))));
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

// ---- shard context ----------------------------------------------------------------------
await Record("shard_context_ids", s => Users(s).ShardContext(b => b.ByDocumentId("users/1").ByDocumentIds(new[] { "USERS/1", "users/2" })).WhereEquals("Name", "A"));
await Record("shard_context_prefixes", s => Users(s).ShardContext(b => b.ByPrefix("users/").ByPrefixes(new[] { "Users/", "orders/" })));
await Record("shard_context_twice", s => Users(s).ShardContext(b => b.ByDocumentId("users/1")).ShardContext(b => b.ByDocumentId("users/2")));

// ---- 7.2: query tags ----------------------------------------------------------------------
await Record("with_tag", s => Users(s).WhereEquals("Name", "A").WithTag("dashboard"));
await Record("with_tag_escaped", s => Users(s).WithTag("reports/a b&c=d"));
await Record("with_tag_twice", s => Users(s).WithTag("first").WithTag("second"));
await Record("with_tag_projection", s => Users(s).WithTag("t").SelectFields<NameAndAge>("Name"));
await Record("with_tag_raw", s => s.Advanced.AsyncRawQuery<User>("from Users").WithTag("raw"));
await Record("with_tag_customization", s => s.Query<User>().Customize(c => c.WithTag("custom")).ToAsyncDocumentQuery());
await Record("error_with_tag_blank", s => Users(s).WithTag(" "));
await Record("error_with_tag_empty", s => Users(s).WithTag(""));

// ---- 7.2: nulls ordering ---------------------------------------------------------------------
await Record("order_by_nulls_first", s => Users(s).OrderBy("Name", NullsOrdering.First));
await Record("order_by_nulls_last", s => Users(s).OrderBy("Name", NullsOrdering.Last));
await Record("order_by_nulls_default", s => Users(s).OrderBy("Name", NullsOrdering.Default));
await Record("order_by_long_nulls_first", s => Users(s).OrderBy("Age", NullsOrdering.First, OrderingType.Long));
await Record("order_by_descending_nulls_first", s => Users(s).OrderByDescending("Name", NullsOrdering.First));
await Record("order_by_descending_double_nulls_last", s => Users(s).OrderByDescending("Score", NullsOrdering.Last, OrderingType.Double));
await Record("order_by_nulls_then_order_by", s => Users(s).OrderBy("Name", NullsOrdering.Last).OrderByDescending("Age", OrderingType.Long));
await Record("order_by_distance_nulls_first", s => Indexed(s).OrderByDistance("Location", 32.1, -85.4, NullsOrdering.First));
await Record("order_by_distance_round_nulls_last", s => Indexed(s).OrderByDistance("Location", 32.1, -85.4, 0.5, NullsOrdering.Last));
await Record("order_by_distance_wkt_nulls_first", s => Indexed(s).OrderByDistance("Location", "POINT(-85.4 32.1)", NullsOrdering.First));
await Record("order_by_distance_wkt_round_nulls_last", s => Indexed(s).OrderByDistance("Location", "POINT(-85.4 32.1)", 2, NullsOrdering.Last));
await Record("order_by_distance_descending_nulls_last", s => Indexed(s).OrderByDistanceDescending("Location", 32.1, -85.4, NullsOrdering.Last));
await Record("order_by_distance_descending_round_nulls_first", s => Indexed(s).OrderByDistanceDescending("Location", 32.1, -85.4, 0.5, NullsOrdering.First));
await Record("order_by_distance_descending_wkt_nulls_first", s => Indexed(s).OrderByDistanceDescending("Location", "POINT(-85.4 32.1)", NullsOrdering.First));
await Record("order_by_distance_descending_wkt_round_nulls_last", s => Indexed(s).OrderByDistanceDescending("Location", "POINT(-85.4 32.1)", 2, NullsOrdering.Last));
await Record("order_by_distance_dynamic_point_nulls_first", s => Users(s).OrderByDistance(new PointField("Latitude", "Longitude").RoundTo(100), 32.1, -85.4, NullsOrdering.First));
await Record("order_by_distance_dynamic_wkt_nulls_last", s => Users(s).OrderByDistance(new WktField("Shape"), "POINT(-85.4 32.1)", NullsOrdering.Last));
await Record("order_by_distance_descending_dynamic_point_nulls_last", s => Users(s).OrderByDistanceDescending(new PointField("Latitude", "Longitude"), 32.1, -85.4, NullsOrdering.Last));
await Record("order_by_distance_descending_dynamic_wkt_nulls_first", s => Users(s).OrderByDistanceDescending(new WktField("Shape").RoundTo(0.5), "POINT(-85.4 32.1)", NullsOrdering.First));

// ---- 7.2: server-side now() and today() ------------------------------------------------------
await Record("where_greater_than_now", s => Users(s).WhereGreaterThan("Birthday", RavenDocumentQuery.Now()));
await Record("where_less_than_now_offset", s => Users(s).WhereLessThan("Birthday", RavenDocumentQuery.Now("+30d")));
await Record("where_greater_than_or_equal_today", s => Users(s).WhereGreaterThanOrEqual("Birthday", RavenDocumentQuery.Today()));
await Record("where_less_than_or_equal_today", s => Users(s).WhereLessThanOrEqual("Birthday", RavenDocumentQuery.Today()));
await Record("where_equals_now", s => Users(s).WhereEquals("Birthday", RavenDocumentQuery.Now()));
await Record("where_not_equals_today", s => Users(s).WhereNotEquals("Birthday", RavenDocumentQuery.Today()));
await Record("where_not_now", s => Users(s).Not.WhereGreaterThan("Birthday", RavenDocumentQuery.Now("-1h")));
await Record("where_equals_raven_cmpxchg", s => Users(s).WhereEquals("Name", RavenDocumentQuery.CmpXchg("names/john")));
await Record("filter_now", s => Users(s).Filter(f => f.GreaterThan("Birthday", RavenDocumentQuery.Now()).AndAlso().LessThan("Birthday", RavenDocumentQuery.Today())));

// ---- 7.2: vector search ----------------------------------------------------------------------
await Record("vector_text", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")));
await Record("vector_text_similarity", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal"), minimumSimilarity: 0.75f));
await Record("vector_text_candidates", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal"), numberOfCandidates: 20));
await Record("vector_text_all_options", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal"), 0.1f, 5, true));
await Record("vector_text_exact", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal"), isExact: true));
await Record("vector_text_int8", s => Users(s).VectorSearch(f => f.WithText("Name").TargetQuantization(VectorEmbeddingType.Int8), v => v.ByText("animal")));
await Record("vector_text_binary", s => Users(s).VectorSearch(f => f.WithText("Name").TargetQuantization(VectorEmbeddingType.Binary), v => v.ByText("animal")));
await Record("vector_text_task", s => Users(s).VectorSearch(f => f.WithText("Name").UsingTask("embeddings-task"), v => v.ByText("animal")));
await Record("vector_text_task_int8", s => Users(s).VectorSearch(f => f.WithText("Name").TargetQuantization(VectorEmbeddingType.Int8).UsingTask("embeddings-task"), v => v.ByText("animal")));
await Record("vector_text_value_task", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal", "embeddings-task")));
await Record("vector_texts", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByTexts(new[] { "cat", "dog" })));
await Record("vector_texts_value_task", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByTexts(new[] { "cat", "dog" }, "embeddings-task")));
await Record("vector_for_document", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ForDocument("users/1")));
await Record("vector_for_document_task", s => Users(s).VectorSearch(f => f.WithText("Name").UsingTask("embeddings-task"), v => v.ForDocument("users/1")));
await Record("vector_embedding_single", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new[] { 0.1f, -0.25f, 3.5f })));
await Record("vector_embedding_single_int8", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector").TargetQuantization(VectorEmbeddingType.Int8), v => v.ByEmbedding(new[] { 0.1f, -0.25f, 3.5f })));
await Record("vector_embedding_single_binary", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector").TargetQuantization(VectorEmbeddingType.Binary), v => v.ByEmbedding(new[] { 0.1f, -0.25f, 3.5f })));
await Record("vector_raven_vector_float", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new RavenVector<float>(new[] { 0.1f, -0.25f, 3.5f }))));
await Record("vector_raven_vector_double", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new RavenVector<double>(new[] { 0.1, -0.25, 3.5 }))));
await Record("vector_raven_vector_sbyte", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Int8), v => v.ByEmbedding(new RavenVector<sbyte>(new sbyte[] { 1, -2, 127 }))));
await Record("vector_embedding_int8", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Int8), v => v.ByEmbedding(new sbyte[] { 1, -2, 127 })));
await Record("vector_embedding_binary", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Binary), v => v.ByEmbedding(new byte[] { 0b1010_0000, 255 })));
await Record("vector_embedding_doubles", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new[] { 0.5, -1.25 })));
await Record("vector_embedding_list", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new List<float> { 0.5f, -1.25f })));
await Record("vector_embeddings", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbeddings(new[] { new[] { 0.5f, -1.25f }, new[] { 2f, 0f } })));
await Record("vector_embedding_list_inexact", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new List<float> { 0.1f, 1e-8f, 3e9f })));
await Record("vector_embedding_ints", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new[] { 1, -2, 3 })));
await Record("vector_embedding_longs", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new[] { 1L, -2L })));
await Record("vector_embedding_doubles_inexact", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbedding(new[] { 0.1, 1e-8, 3e20 })));
await Record("vector_embeddings_inexact", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbeddings(new[] { new[] { 0.1f } })));
await Record("vector_embeddings_bytes", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Binary), v => v.ByEmbeddings(new[] { new byte[] { 1, 2 }, new byte[] { 255 } })));
await Record("vector_embeddings_sbytes", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Int8), v => v.ByEmbeddings(new[] { new sbyte[] { 1, -2 } })));
await Record("vector_embeddings_doubles", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector"), v => v.ByEmbeddings(new[] { new[] { 0.1, 2.0 } })));
await Record("vector_base64", s => Users(s).VectorSearch(f => f.WithBase64("Vector"), v => v.ByBase64("AAAAPwAAoL8=")));
await Record("vector_base64_many", s => Users(s).VectorSearch(f => f.WithBase64("Vector"), v => v.ByBase64(new[] { "AAAAPwAAoL8=", "AAAAQAAAAAA=" })));
await Record("vector_base64_int8", s => Users(s).VectorSearch(f => f.WithBase64("Vector", VectorEmbeddingType.Int8), v => v.ByBase64("AQL/")));
await Record("vector_field_text", s => Users(s).VectorSearch(f => f.WithField("NameVector"), v => v.ByText("animal")));
await Record("vector_field_embedding", s => Users(s).VectorSearch(f => f.WithField("NameVector"), v => v.ByEmbedding(new[] { 0.5f, -1.25f })));
await Record("vector_field_document", s => Users(s).VectorSearch(f => f.WithField("NameVector"), v => v.ForDocument("users/1")));
await Record("vector_index", s => s.Advanced.AsyncDocumentQuery<User>("Users/ByVector").VectorSearch(f => f.WithField("Vector"), v => v.ByText("animal")));
await Record("vector_escaped_field", s => Users(s).VectorSearch(f => f.WithText("Full Name"), v => v.ByText("animal")));
await Record("vector_boost", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")).Boost(2));
await Record("vector_exact_boost", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal"), isExact: true).Boost(0.5m));
await Record("vector_and_where", s => Users(s).WhereEquals("Active", true).AndAlso().VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")));
await Record("vector_after_where", s => Users(s).WhereEquals("Active", true).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")));
await Record("vector_then_where", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")).WhereEquals("Active", true));
await Record("vector_not_then_where", s => Users(s).Not.VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")).AndAlso().WhereEquals("Active", true));
await Record("vector_in_subclause", s => Users(s).OpenSubclause().VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")).CloseSubclause());
await Record("vector_not", s => Users(s).Not.VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")));
await Record("vector_two", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("cat")).OrElse().VectorSearch(f => f.WithText("Tags"), v => v.ByText("dog"), 0.5f));
await Record("vector_select_fields", s => Users(s).VectorSearch(f => f.WithText("Name"), v => v.ByText("animal")).SelectFields<NameAndAge>("Name"));
await Record("error_vector_no_value", s => Users(s).VectorSearch(f => f.WithText("Name"), v => { }));
await Record("error_vector_two_tasks", s => Users(s).VectorSearch(f => f.WithText("Name").UsingTask("a"), v => v.ByText("animal", "b")));
await Record("error_vector_text_to_text", s => Users(s).VectorSearch(f => f.WithText("Name").TargetQuantization(VectorEmbeddingType.Text), v => v.ByText("animal")));
await Record("error_vector_embedding_to_text", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector").TargetQuantization(VectorEmbeddingType.Text), v => v.ByEmbedding(new[] { 1f })));
await Record("error_vector_requantize", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Int8).TargetQuantization(VectorEmbeddingType.Binary), v => v.ByEmbedding(new sbyte[] { 1 })));
await Record("error_vector_int8_to_single", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Int8).TargetQuantization(VectorEmbeddingType.Single), v => v.ByEmbedding(new sbyte[] { 1 })));
await Record("vector_int8_to_int8", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Int8).TargetQuantization(VectorEmbeddingType.Int8), v => v.ByEmbedding(new sbyte[] { 1 })));
await Record("error_vector_field_quantization", s => Users(s).VectorSearch(f => ((IVectorEmbeddingField)f.WithField("NameVector")).TargetQuantization(VectorEmbeddingType.Int8), v => v.ByEmbedding(new[] { 1f })));
await Record("error_vector_stored_text", s => Users(s).VectorSearch(f => f.WithEmbedding("Vector", VectorEmbeddingType.Text), v => v.ByEmbedding(new[] { 1f })));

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

// ---- 7.2: VectorQuantizer ------------------------------------------------------------------
var quantizer = new JsonArray();
foreach (var input in new[]
{
    new[] { 0.1f, -0.25f, 3.5f },
    new[] { 1f, -1f, 0.5f, -0.5f, 0.25f, 0f, -0f, 2f, -3f },
    new[] { 0.004f, 0.996f, -1f, 0.5039f, 0.4961f },
    new[] { 63.5f, 127f, -63.5f, 1.5f },
})
{
    quantizer.Add(new JsonObject
    {
        ["input"] = new JsonArray(input.Select(f => (JsonNode)JsonValue.Create(BitConverter.SingleToInt32Bits(f))).ToArray()),
        ["int8"] = new JsonArray(VectorQuantizer.ToInt8(input).Select(b => (JsonNode)JsonValue.Create((int)b)).ToArray()),
        ["int1"] = new JsonArray(VectorQuantizer.ToInt1(input).Select(b => (JsonNode)JsonValue.Create((int)b)).ToArray()),
    });
}
File.WriteAllText(Path.Combine(outDir, "vector_quantizer.json"),
    quantizer.ToJsonString(new JsonSerializerOptions { WriteIndented = true }).Replace("\r\n", "\n") + "\n", new UTF8Encoding(false));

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
    public DateTime Birthday { get; set; }
    public float[] Vector { get; set; }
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
