# Captured index responses

Captured from `ravendb/ravendb:7.2.11-ubuntu.24.04-x64` (unsecured, no license),
database `fixtures`. Recapture them when the upstream pin moves.

## Setup

1. `PUT /admin/databases?name=fixtures&replicationFactor=1`
2. `POST /databases/fixtures/bulk_docs`:
   - `users/1` (Name `Fitzchak`, LastName `Doe`, Age 30)
   - `users/2` (Name `Arek`, LastName `Smith`, Age 0)
   - `companies/1` (Name `HR`), with counter `HeartRate` = 7 and one `HeartRate` time series
     entry
3. `PUT /databases/fixtures/admin/indexes` with:
   - `Users/ByName`: a map with field options, configuration and an additional source
   - `Users/Failing`: `10 / u.Age`, which fails for `users/2`
   - `Users/CountByLastName`: a map-reduce with an output collection and reference documents
   - `Companies/ByHeartRate`: a counters index
   - `Companies/ByHeartRateTs`: a time series index
   - `Users/ByNameJs`: a JavaScript map
4. Two queries create auto indexes (`from Users where Name = $p0 order by Age as long` and
   `from Users group by LastName select count()`).
5. `PUT /databases/fixtures/admin/indexes` with `Users/Rolling` (`DeploymentMode` `Rolling`),
   so the record has rolling indexes and history with deployments.
6. (7.2) `dtos/1` and `dtos/2` with three-value `Embedding` arrays; `PUT
   /databases/fixtures/admin/indexes` with `Dtos/ByVector` (Corax; `Embedding` as a vector
   field `Single` to `Int8` with 3 dimensions, 10 edges and 20 candidates, `Plain` with
   default vector options) and `Users/SchemaErrors` (`Schema.GetErrorsFor(u)`, with a
   schema for `Users`); the query `from Dtos where vector.search(Embedding, $p0)` creates an
   auto index over a vector field.

## Files

| File | Request |
|---|---|
| `put_indexes_result.json` | `PUT /admin/indexes` (step 3) |
| `get_index.json` | `GET /indexes?name=Users%2FByName` |
| `get_indexes.json` | `GET /indexes?start=0&pageSize=25` (before step 4) |
| `get_index_names.json` | `GET /indexes?start=0&pageSize=25&namesOnly=true` (before step 4) |
| `get_index_statistics.json` | `GET /indexes/stats?name=Users%2FCountByLastName` |
| `get_indexes_statistics.json` | `GET /indexes/stats` (after step 5) |
| `get_indexing_status.json` | `GET /indexes/status` |
| `get_index_errors.json` | `GET /indexes/errors` |
| `get_terms.json` | `GET /indexes/terms?name=Users%2FByName&field=Name&fromValue=&pageSize=` |
| `get_index_performance_statistics.json` | `GET /indexes/performance?&name=Users%2FByName` |
| `index_has_changed.json` | `POST /indexes/has-changed` with a changed `Users/Failing` map |
| `database_record_with_indexes.json` | `GET /admin/databases?name=fixtures` (after step 5) |
| `stats_with_indexes.json` | `GET /stats` (after step 5) |
| `get_index_vector.json` | `GET /indexes?name=Dtos%2FByVector` (after step 6; the server writes `NumberOfEdges` and `NumberOfCandidatesForIndexing` as strings) |
| `get_index_schema_definitions.json` | `GET /indexes?name=Users%2FSchemaErrors` (after step 6) |
| `database_record_with_vector_indexes.json` | `GET /admin/databases?name=fixtures` (after step 6) |

Paths without `/admin/databases` are under `/databases/fixtures`.
