//! Port of `Raven.Client/Documents/Session/InMemoryDocumentSessionOperations.Patch.cs` and
//! `IAsyncAdvancedSessionOperations.Patch.cs`: patches built from paths and values.
//!
//! C# takes the path as an expression (`x => x.Address.City`) and compiles it to JavaScript;
//! here the path is that JavaScript as a string (`"Address.City"`, `"Lines[0].Quantity"`), and
//! values are anything [`Serialize`]. The array and dictionary adders
//! ([`JavaScriptArray`], [`JavaScriptDictionary`]) record the operations C#'s
//! `JavaScriptArray<U>`/`JavaScriptDictionary<TKey, TValue>` expressions stand for.
//!
//! With [`SessionPatchBehavior::JsonPatch`] (the conventions' default, RavenDB 7.2), a patch
//! that fits is sent as an RFC 6902 JSON patch: setting a value that serializes to null, a
//! boolean, a number or a string at a path of property names and array indexes
//! (`"Address.City"`, `"Lines[0].Quantity"`), adding to or removing from an array, and adding
//! or removing keys of a map. The rest (objects and arrays as values, other paths,
//! `remove_all`, increments, `add_or_*`) stays JavaScript, as does every patch of a document
//! that already has a JavaScript patch waiting for `save_changes`.
//!
//! Patches of the same document made before `save_changes` are merged into one patch
//! command (C#'s `TryMergePatches` and `TryMergeJsonPatches`).

use super::document::Document;
use super::entity_to_json::{to_document_body, with_metadata};
use super::in_memory_document_session_operations::{
    DeferredCommand, DeferredKey, identity_property,
};
use super::{AdvancedSessionOperations, Doc};
use crate::constants::documents::metadata;
use crate::documents::commands::batches::{
    CommandData, CommandType, JsonPatchCommandData, JsonPatchDocument, PatchCommandData,
};
use crate::documents::conventions::{EntityRef, SessionPatchBehavior};
use crate::documents::operations::PatchRequest;
use crate::exceptions::{Error, Result};
use serde::Serialize;
use serde_json::{Map, Value};

/// Port of `JavaScriptArray<U>`: what [`patch_array`](AdvancedSessionOperations::patch_array)
/// and [`add_or_patch_array`](AdvancedSessionOperations::add_or_patch_array) do to the array.
/// Each call adds a statement to the patch script, in order.
#[derive(Debug, Default)]
pub struct JavaScriptArray {
    operations: Vec<ArrayOperation>,
    error: Option<Error>,
}

#[derive(Debug)]
enum ArrayOperation {
    Push(Vec<Value>),
    RemoveAt(i64),
    RemoveAll {
        parameter: String,
        condition: String,
    },
}

impl JavaScriptArray {
    fn value<T: Serialize + ?Sized>(&mut self, value: &T) -> Option<Value> {
        match serde_json::to_value(value) {
            Ok(value) => Some(value),
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(Error::serialization("the patch value", error));
                }
                None
            }
        }
    }

    /// Port of `Add(u)`: appends `value` (JavaScript `push`).
    pub fn push<T: Serialize + ?Sized>(mut self, value: &T) -> Self {
        if let Some(value) = self.value(value) {
            self.operations.push(ArrayOperation::Push(vec![value]));
        }
        self
    }

    /// Port of `Add(params U[] u)`: appends every value, in one `push`.
    pub fn push_many<I, T>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Serialize,
    {
        let values: Vec<Value> = values.into_iter().filter_map(|v| self.value(&v)).collect();
        if !values.is_empty() {
            self.operations.push(ArrayOperation::Push(values));
        }
        self
    }

    /// Port of `RemoveAt(index)`: removes the item at `index` (JavaScript `splice(index, 1)`).
    pub fn remove_at(mut self, index: i64) -> Self {
        self.operations.push(ArrayOperation::RemoveAt(index));
        self
    }

    /// Port of `RemoveAll(predicate)`: removes the items for which the JavaScript
    /// `condition` holds, with each item named `parameter` (C# compiles the lambda
    /// `x => x.Name == "a"`; here it is `remove_all("x", "x.Name == 'a'")`).
    pub fn remove_all(
        mut self,
        parameter: impl Into<String>,
        condition: impl Into<String>,
    ) -> Self {
        self.operations.push(ArrayOperation::RemoveAll {
            parameter: parameter.into(),
            condition: condition.into(),
        });
        self
    }

    /// Port of `TryCreateArrayJsonPatch`: the JSON patch for these operations, or `None` when
    /// one of them needs JavaScript (`remove_all`, a value that is an object or an array) or
    /// the path isn't a JSON pointer.
    fn json_patch(&self, path: &str) -> Result<Option<JsonPatchDocument>> {
        if self.error.is_some() || self.operations.is_empty() {
            return Ok(None);
        }
        let Some((pointer, _)) = json_pointer(path) else {
            return Ok(None);
        };
        let mut patch = JsonPatchDocument::new();
        for operation in &self.operations {
            match operation {
                ArrayOperation::Push(values) => {
                    for value in values {
                        if !fits_json_patch(value) {
                            return Ok(None);
                        }
                        patch = patch.add(format!("{pointer}/-"), value)?;
                    }
                }
                ArrayOperation::RemoveAt(index) => {
                    patch = patch.remove(format!("{pointer}/{index}"));
                }
                ArrayOperation::RemoveAll { .. } => return Ok(None),
            }
        }
        Ok(Some(patch))
    }

    /// The script and its arguments (C#'s `CreatePatchRequest`, with the arguments named
    /// as C#'s `CustomMethods` names them: `arg_{n}_{suffix}`).
    fn into_patch(self, path: &str, suffix: usize) -> Result<PatchRequest> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut request = PatchRequest::new("");
        let mut lines = Vec::with_capacity(self.operations.len());
        let mut count = 0;
        let mut next = |request: &mut PatchRequest, value: Value| {
            let name = format!("arg_{count}_{suffix}");
            count += 1;
            request.set_value(name.clone(), value);
            format!("args.{name}")
        };
        for operation in self.operations {
            match operation {
                ArrayOperation::Push(values) => {
                    let args: Vec<String> = values
                        .into_iter()
                        .map(|value| next(&mut request, value))
                        .collect();
                    lines.push(format!("this.{path}.push({});", args.join(", ")));
                }
                ArrayOperation::RemoveAt(index) => {
                    let arg = next(&mut request, Value::from(index));
                    lines.push(format!("this.{path}.splice({arg}, 1);"));
                }
                ArrayOperation::RemoveAll {
                    parameter,
                    condition,
                } => lines.push(format!(
                    "this.{path} = this.{path}.filter({parameter} =>  !({condition}));"
                )),
            }
        }
        if lines.is_empty() {
            return Err(Error::invalid_argument(
                "The array adder must do something: call push, push_many, remove_at or remove_all.",
            ));
        }
        request.script = lines.join("\n");
        Ok(request)
    }
}

/// Port of `JavaScriptDictionary<TKey, TValue>`: what
/// [`patch_dictionary`](AdvancedSessionOperations::patch_dictionary) does to the object at
/// the path. Any string is a key: a JSON patch escapes it, a JavaScript patch quotes it.
#[derive(Debug, Default)]
pub struct JavaScriptDictionary {
    operations: Vec<DictionaryOperation>,
    error: Option<Error>,
}

#[derive(Debug)]
enum DictionaryOperation {
    Add(String, Value),
    Remove(String),
}

impl JavaScriptDictionary {
    /// The JSON patch for these operations, or `None` when one of them needs JavaScript (a
    /// blank key, a value that is an object or an array) or the path isn't a JSON pointer.
    fn json_patch(&self, path: &str) -> Result<Option<JsonPatchDocument>> {
        let Some((pointer, _)) = json_pointer(path) else {
            return Ok(None);
        };
        let mut patch = JsonPatchDocument::new();
        for operation in &self.operations {
            match operation {
                DictionaryOperation::Add(key, value) => {
                    if !is_valid_json_pointer_segment(key) || !fits_json_patch(value) {
                        return Ok(None);
                    }
                    let key = escape_json_pointer_segment(key);
                    patch = patch.add(format!("{pointer}/{key}"), value)?;
                }
                DictionaryOperation::Remove(key) => {
                    if !is_valid_json_pointer_segment(key) {
                        return Ok(None);
                    }
                    let key = escape_json_pointer_segment(key);
                    patch = patch.remove(format!("{pointer}/{key}"));
                }
            }
        }
        Ok(Some(patch))
    }

    /// Port of `Add(key, value)`: sets `key` to `value`.
    pub fn add<T: Serialize + ?Sized>(mut self, key: impl Into<String>, value: &T) -> Self {
        match serde_json::to_value(value) {
            Ok(value) => self
                .operations
                .push(DictionaryOperation::Add(key.into(), value)),
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(Error::serialization("the patch value", error));
                }
            }
        }
        self
    }

    /// Port of `Remove(key)`: deletes `key`.
    pub fn remove(mut self, key: impl Into<String>) -> Self {
        self.operations
            .push(DictionaryOperation::Remove(key.into()));
        self
    }
}

impl AdvancedSessionOperations {
    /// Port of `Patch<T, U>(id, path, value)`: sets the value at `path` (JavaScript, such as
    /// `"Address.City"`) of the document `id` when `save_changes` runs.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// session.advanced().patch("users/1", "Name", "Jane")?;
    /// session.advanced().increment("users/1", "Visits", &1)?;
    /// session
    ///     .advanced()
    ///     .patch_array("users/1", "Tags", |tags| tags.push("vip"))?;
    /// session.save_changes().await?;
    /// # Ok(()) }
    /// ```
    pub fn patch<V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        let id = id.into();
        let value = to_value(value)?;
        if self.uses_json_patch(&id)
            && fits_json_patch(&value)
            && let Some((pointer, named_member)) = json_pointer(path)
        {
            // As `this.x = value` does: a named member is created or replaced ("add"), an
            // array element is overwritten in place ("replace"; "add" would insert).
            let patch = if named_member {
                JsonPatchDocument::new().add(pointer, &value)?
            } else {
                JsonPatchDocument::new().replace(pointer, &value)?
            };
            self.defer_json_patch(id, patch);
            return Ok(());
        }
        let name = self.next_patch_value_name();
        let request =
            PatchRequest::new(format!("this.{path} = args.{name};")).with_value(name, value);
        self.defer_patch(id, request);
        Ok(())
    }

    /// Port of `Patch<T, U>(T entity, path, value)`: [`patch`](Self::patch) for a tracked
    /// entity.
    pub fn patch_entity<T, V: Serialize + ?Sized>(
        &mut self,
        doc: &Doc<T>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        let id = self.patch_id_of(doc)?;
        self.patch(id, path, value)
    }

    /// Port of `Increment<T, U>(id, path, valToAdd)`: adds `value` to the number at `path`
    /// (which starts from `value` when missing).
    pub fn increment<V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        let id = id.into();
        let request = self.increment_request(path, value)?;
        self.defer_patch(id, request);
        Ok(())
    }

    /// Port of `Increment<T, U>(T entity, path, valToAdd)`.
    pub fn increment_entity<T, V: Serialize + ?Sized>(
        &mut self,
        doc: &Doc<T>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        let id = self.patch_id_of(doc)?;
        self.increment(id, path, value)
    }

    /// Port of `AddOrIncrement<T, TU>(id, entity, path, valToAdd)`: increments the number
    /// at `path`, or creates the document from `entity` if it doesn't exist.
    pub fn add_or_increment<T: Document, V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        entity: &T,
        path: &str,
        value: &V,
    ) -> Result<()> {
        let id = id.into();
        let request = self.increment_request(path, value)?;
        let document = self.new_document(&id, entity)?;
        let command = PatchCommandData::new(id, None, request).create_if_missing(&document)?;
        self.defer(command);
        Ok(())
    }

    /// Port of `AddOrPatch<T, TU>(id, entity, path, value)`: sets the value at `path`, or
    /// creates the document from `entity` if it doesn't exist.
    pub fn add_or_patch<T: Document, V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        entity: &T,
        path: &str,
        value: &V,
    ) -> Result<()> {
        let id = id.into();
        let value = to_value(value)?;
        let name = self.next_patch_value_name();
        let request =
            PatchRequest::new(format!("this.{path} = args.{name};")).with_value(name, value);
        let document = self.new_document(&id, entity)?;
        let command = PatchCommandData::new(id, None, request).create_if_missing(&document)?;
        self.defer(command);
        Ok(())
    }

    /// Port of `AddOrPatch<T, TU>(id, entity, path, arrayAdder)`: changes the array at
    /// `path`, or creates the document from `entity` if it doesn't exist.
    pub fn add_or_patch_array<T, F>(
        &mut self,
        id: impl Into<String>,
        entity: &T,
        path: &str,
        adder: F,
    ) -> Result<()>
    where
        T: Document,
        F: FnOnce(JavaScriptArray) -> JavaScriptArray,
    {
        let id = id.into();
        let suffix = self.next_patch_custom_suffix();
        let request = adder(JavaScriptArray::default()).into_patch(path, suffix)?;
        let document = self.new_document(&id, entity)?;
        // C# counts a value here too.
        self.patch_values_count += 1;
        let command = PatchCommandData::new(id, None, request).create_if_missing(&document)?;
        self.defer(command);
        Ok(())
    }

    /// Port of `Patch<T, U>(id, path, arrayAdder)`: changes the array at `path`.
    pub fn patch_array<F>(&mut self, id: impl Into<String>, path: &str, adder: F) -> Result<()>
    where
        F: FnOnce(JavaScriptArray) -> JavaScriptArray,
    {
        let id = id.into();
        let array = adder(JavaScriptArray::default());
        if self.uses_json_patch(&id)
            && let Some(patch) = array.json_patch(path)?
        {
            self.defer_json_patch(id, patch);
            return Ok(());
        }
        let suffix = self.next_patch_custom_suffix();
        let request = array.into_patch(path, suffix)?;
        self.defer_patch(id, request);
        Ok(())
    }

    /// Port of `Patch<T, U>(T entity, path, arrayAdder)`.
    pub fn patch_array_entity<T, F>(&mut self, doc: &Doc<T>, path: &str, adder: F) -> Result<()>
    where
        F: FnOnce(JavaScriptArray) -> JavaScriptArray,
    {
        let id = self.patch_id_of(doc)?;
        self.patch_array(id, path, adder)
    }

    /// Port of `Patch<T, TKey, TValue>(id, path, dictionaryAdder)`: adds or removes keys of
    /// the object at `path`.
    pub fn patch_dictionary<F>(&mut self, id: impl Into<String>, path: &str, adder: F) -> Result<()>
    where
        F: FnOnce(JavaScriptDictionary) -> JavaScriptDictionary,
    {
        let id = id.into();
        let dictionary = adder(JavaScriptDictionary::default());
        if let Some(error) = dictionary.error {
            return Err(error);
        }
        if dictionary.operations.is_empty() {
            return Err(Error::invalid_argument(
                "The dictionary adder must do something: call add or remove.",
            ));
        }
        if self.uses_json_patch(&id)
            && let Some(patch) = dictionary.json_patch(path)?
        {
            self.defer_json_patch(id, patch);
            return Ok(());
        }
        let mut request = PatchRequest::new("");
        let mut lines = Vec::with_capacity(dictionary.operations.len());
        for operation in dictionary.operations {
            match operation {
                DictionaryOperation::Add(key, value) => {
                    let name = self.next_patch_value_name();
                    let key = js_string_literal(&key);
                    lines.push(format!("this.{path}[{key}] = args.{name};"));
                    request.set_value(name, value);
                }
                DictionaryOperation::Remove(key) => {
                    let key = js_string_literal(&key);
                    lines.push(format!("delete this.{path}[{key}];"));
                }
            }
        }
        request.script = lines.join("\n");
        self.defer_patch(id, request);
        Ok(())
    }

    /// Port of `Patch<T, TKey, TValue>(T entity, path, dictionaryAdder)`.
    pub fn patch_dictionary_entity<T, F>(
        &mut self,
        doc: &Doc<T>,
        path: &str,
        adder: F,
    ) -> Result<()>
    where
        F: FnOnce(JavaScriptDictionary) -> JavaScriptDictionary,
    {
        let id = self.patch_id_of(doc)?;
        self.patch_dictionary(id, path, adder)
    }

    // --- helpers ------------------------------------------------------------------------

    fn next_patch_value_name(&mut self) -> String {
        let name = format!("val_{}", self.patch_values_count);
        self.patch_values_count += 1;
        name
    }

    fn next_patch_custom_suffix(&mut self) -> usize {
        let suffix = self.patch_custom_count;
        self.patch_custom_count += 1;
        suffix
    }

    fn increment_request<V: Serialize + ?Sized>(
        &mut self,
        path: &str,
        value: &V,
    ) -> Result<PatchRequest> {
        let value = to_value(value)?;
        let name = self.next_patch_value_name();
        let variable = format!("this.{path}");
        let arg = format!("args.{name}");
        Ok(PatchRequest::new(format!(
            "{variable} = {variable} ? {variable} + {arg} : {arg};"
        ))
        .with_value(name, value))
    }

    /// C#'s `GetMetadataFor(entity)[@id]`.
    fn patch_id_of<T>(&self, doc: &Doc<T>) -> Result<String> {
        if !self.documents_by_entity.contains_key(&doc.key()) {
            return Err(Error::invalid_operation(
                "Entity is not associated with the session, cannot patch unknown entity instance",
            ));
        }
        self.get_document_id(doc).ok_or_else(|| {
            Error::invalid_operation("The entity has no id yet: save it before patching it.")
        })
    }

    /// The document `AddOrPatch` creates: the entity with `@collection` and the type-name
    /// metadata (C#'s `JsonConverter.ToBlittable(entity, new DocumentInfo { … })`).
    fn new_document<T: Document>(&self, id: &str, entity: &T) -> Result<Value> {
        let entity_type = super::document::entity_type_of::<T>();
        let mut meta = Map::new();
        if let Some(collection) = self
            .conventions
            .collection_name_for_entity(EntityRef::with_type(entity, entity_type))?
        {
            meta.insert(metadata::COLLECTION.to_owned(), Value::String(collection));
        }
        if let Some((key, name)) = self.conventions.type_name_metadata(&entity_type) {
            meta.insert(key.to_owned(), Value::String(name));
        }
        let value = serde_json::to_value(entity).map_err(|e| {
            Error::serialization(
                &format!("the entity {id} ({})", std::any::type_name::<T>()),
                e,
            )
        })?;
        let body = to_document_body(
            value,
            identity_property(&T::DESCRIPTOR, &self.conventions),
            None,
            id,
            std::any::type_name::<T>(),
        )?;
        Ok(with_metadata(body, &meta))
    }

    /// Whether a patch of `id` may be a JSON patch: the conventions ask for them
    /// (C#'s `UseJsonPatchInSessionPatchMethods`) and no JavaScript patch of the document
    /// waits for `save_changes` (`HasExistingJavaScriptPatch`).
    fn uses_json_patch(&self, id: &str) -> bool {
        self.conventions.session_patch_behavior() == SessionPatchBehavior::JsonPatch
            && !self.deferred_commands_dictionary.contains_key(&(
                id.to_owned(),
                CommandType::Patch,
                None,
            ))
    }

    /// Takes the deferred command at `key` out of the deferred commands when `wanted` says
    /// it is the right kind (C#'s `DeferredCommands.Remove(command)`).
    fn take_deferred(
        &mut self,
        key: &DeferredKey,
        wanted: fn(&DeferredCommand) -> bool,
    ) -> Option<DeferredCommand> {
        let index = self
            .deferred_commands_dictionary
            .get(key)
            .copied()
            .filter(|&index| self.deferred_commands.get(index).is_some_and(wanted))?;
        let taken = self.deferred_commands.remove(index);
        // The dictionary holds indexes: rebuild it for the commands that moved.
        let commands = std::mem::take(&mut self.deferred_commands);
        self.deferred_commands_dictionary.clear();
        for command in commands {
            self.defer_command(command);
        }
        Some(taken)
    }

    /// Port of `TryMergePatches` and the `Defer` that follows: a patch of a document that
    /// already has a deferred patch is merged into it (and moves to the end, as in C#).
    fn defer_patch(&mut self, id: String, request: PatchRequest) {
        let key = (id.clone(), CommandType::Patch, None);
        let Some(DeferredCommand::Patch(old)) =
            self.take_deferred(&key, |command| matches!(command, DeferredCommand::Patch(_)))
        else {
            self.defer(PatchCommandData::new(id, None, request));
            return;
        };
        let old_patch = old.patch();
        let mut merged = PatchRequest::new(format!("{}\n{}", old_patch.script, request.script));
        for (name, value) in old_patch.values() {
            merged.set_value(name, value.clone());
        }
        for (name, value) in request.values() {
            merged.set_value(name, value.clone());
        }
        let id = old.id().map(str::to_owned).unwrap_or(id);
        self.defer(PatchCommandData::new(id, None, merged));
    }

    /// Port of `DeferJsonPatchIfNotMerged`: a JSON patch of a document that already has a
    /// deferred JSON patch is appended to it (which moves to the end, as in C#).
    fn defer_json_patch(&mut self, id: String, patch: JsonPatchDocument) {
        let key = (id.clone(), CommandType::JsonPatch, None);
        let Some(DeferredCommand::JsonPatch(old)) = self.take_deferred(&key, |command| {
            matches!(command, DeferredCommand::JsonPatch(_))
        }) else {
            self.defer(JsonPatchCommandData::new(id, patch));
            return;
        };
        let merged = old.json_patch().clone().append(patch);
        let id = old.id().map(str::to_owned).unwrap_or(id);
        self.defer(JsonPatchCommandData::new(id, merged));
    }
}

/// Port of `ShouldUseJsonPatch`: a value that serializes to null, a boolean, a number or a
/// string goes in a JSON patch; objects and arrays stay JavaScript (C# sends a JSON patch for
/// the values of .NET value types and strings).
fn fits_json_patch(value: &Value) -> bool {
    !matches!(value, Value::Object(_) | Value::Array(_))
}

/// Port of `TryBuildJsonPointer` and `IsNamedMemberAccess` for a JavaScript path: property
/// names joined by dots, each followed by any number of array indexes (`"Address.City"` is
/// `/Address/City`, `"Lines[0].Quantity"` is `/Lines/0/Quantity`). Also returns whether the
/// path ends with a property name rather than an index. Any other path is `None`.
fn json_pointer(path: &str) -> Option<(String, bool)> {
    let mut pointer = String::with_capacity(path.len() + 1);
    let mut named_member = false;
    for part in path.split('.') {
        let (name, mut indexes) = part.split_at(part.find('[').unwrap_or(part.len()));
        let mut chars = name.chars();
        let first = chars.next()?;
        if !(first.is_alphabetic() || first == '_' || first == '$')
            || !chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            return None;
        }
        pointer.push('/');
        pointer.push_str(&escape_json_pointer_segment(name));
        named_member = true;
        while !indexes.is_empty() {
            let rest = indexes.strip_prefix('[')?;
            let end = rest.find(']')?;
            let index = &rest[..end];
            if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            pointer.push('/');
            pointer.push_str(index);
            named_member = false;
            indexes = &rest[end + 1..];
        }
    }
    Some((pointer, named_member))
}

/// Port of `EscapeJsonPointerSegment` (RFC 6901: `~` is `~0`, `/` is `~1`).
fn escape_json_pointer_segment(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

/// Port of `IsValidJsonPointerSegment`: the server rejects blank segments, so blank keys
/// stay JavaScript.
fn is_valid_json_pointer_segment(segment: &str) -> bool {
    !segment.trim().is_empty()
}

/// Port of `FormatKeyForJavaScript`: the key as a JavaScript string literal.
fn js_string_literal(key: &str) -> String {
    Value::String(key.to_owned()).to_string()
}

fn to_value<V: Serialize + ?Sized>(value: &V) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| Error::serialization("the patch value", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentStore;

    fn session_with(behavior: SessionPatchBehavior) -> crate::documents::session::DocumentSession {
        let conventions = crate::documents::conventions::DocumentConventions::builder()
            .session_patch_behavior(behavior)
            .build()
            .unwrap();
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .conventions(conventions)
            .initialize()
            .unwrap();
        store.open_session().unwrap()
    }

    /// A session that sends JavaScript patches only.
    fn session() -> crate::documents::session::DocumentSession {
        session_with(SessionPatchBehavior::JavaScript)
    }

    fn patches(session: &mut crate::documents::session::DocumentSession) -> Vec<Value> {
        let conventions = session.advanced().conventions.clone();
        session
            .advanced()
            .deferred_commands
            .iter()
            .map(|command| {
                serde_json::from_str(command.command().to_json(&conventions).unwrap().get())
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn builds_and_merges_patches_like_csharp() {
        let mut session = session();
        let advanced = session.advanced();
        advanced.patch("users/1", "Name", "Jane").unwrap();
        advanced.increment("users/1", "Visits", &2).unwrap();
        advanced.patch("users/2", "Address.City", "Paris").unwrap();
        let patches = patches(&mut session);
        assert_eq!(patches.len(), 2);
        // The merge happened at `increment`: the merged patch of users/1 was re-deferred
        // then, before users/2 was patched.
        assert_eq!(patches[0]["Id"], "users/1");
        assert_eq!(
            patches[0]["Patch"]["Script"],
            "this.Name = args.val_0;\nthis.Visits = this.Visits ? this.Visits + args.val_1 : args.val_1;"
        );
        assert_eq!(patches[0]["Patch"]["Values"]["val_0"], "Jane");
        assert_eq!(patches[0]["Patch"]["Values"]["val_1"], 2);
        assert_eq!(patches[1]["Id"], "users/2");
        assert_eq!(
            patches[1]["Patch"]["Script"],
            "this.Address.City = args.val_2;"
        );
        assert_eq!(session.advanced().deferred_commands_count(), 2);
    }

    #[test]
    fn builds_array_and_dictionary_scripts() {
        let mut session = session();
        let advanced = session.advanced();
        advanced
            .patch_array("users/1", "Tags", |tags| {
                tags.push("a").push_many(["b", "c"]).remove_at(0)
            })
            .unwrap();
        advanced
            .patch_array("users/2", "Lines", |lines| {
                lines.remove_all("x", "x.Qty == 0")
            })
            .unwrap();
        advanced
            .patch_dictionary("users/3", "Stats", |stats| {
                stats.add("Wins", &3).remove("Losses")
            })
            .unwrap();
        let patches = patches(&mut session);
        assert_eq!(
            patches[0]["Patch"]["Script"],
            "this.Tags.push(args.arg_0_0);\nthis.Tags.push(args.arg_1_0, args.arg_2_0);\nthis.Tags.splice(args.arg_3_0, 1);"
        );
        assert_eq!(patches[0]["Patch"]["Values"]["arg_3_0"], 0);
        assert_eq!(
            patches[1]["Patch"]["Script"],
            "this.Lines = this.Lines.filter(x =>  !(x.Qty == 0));"
        );
        assert_eq!(
            patches[2]["Patch"]["Script"],
            "this.Stats[\"Wins\"] = args.val_0;\ndelete this.Stats[\"Losses\"];"
        );
        let error = session
            .advanced()
            .patch_array("users/1", "Tags", |tags| tags)
            .unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
    }

    #[test]
    fn json_pointers_of_javascript_paths() {
        assert_eq!(json_pointer("Name"), Some(("/Name".to_owned(), true)));
        assert_eq!(
            json_pointer("Address.City"),
            Some(("/Address/City".to_owned(), true))
        );
        assert_eq!(
            json_pointer("Lines[0].Quantity"),
            Some(("/Lines/0/Quantity".to_owned(), true))
        );
        assert_eq!(
            json_pointer("Grid[1][2]"),
            Some(("/Grid/1/2".to_owned(), false))
        );
        for path in [
            "",
            "Address.",
            ".City",
            "Lines[i]",
            "Lines[-1]",
            "Lines[]",
            "Lines[0",
            "Stats['Wins']",
            "Name.length + 1",
            "0Name",
        ] {
            assert_eq!(json_pointer(path), None, "{path}");
        }
        assert_eq!(escape_json_pointer_segment("a~b/c"), "a~0b~1c");
        assert_eq!(js_string_literal("it's \"x\""), "\"it's \\\"x\\\"\"");
    }

    #[test]
    fn sends_json_patches_where_they_fit() {
        let mut session = session_with(SessionPatchBehavior::JsonPatch);
        let advanced = session.advanced();
        advanced.patch("users/1", "Name", "Jane").unwrap();
        advanced.patch("users/1", "Lines[0].Quantity", &3).unwrap();
        advanced.patch("users/1", "Lines[1]", &None::<i32>).unwrap();
        advanced
            .patch_array("users/1", "Tags", |tags| {
                tags.push("a").push_many(["b", "c"]).remove_at(0)
            })
            .unwrap();
        advanced
            .patch_dictionary("users/1", "Stats", |stats| {
                stats.add("a/b", &3).remove("Losses")
            })
            .unwrap();
        let patches = patches(&mut session);
        assert_eq!(patches.len(), 1, "{patches:?}");
        assert_eq!(patches[0]["Type"], "JsonPatch");
        assert_eq!(patches[0]["Id"], "users/1");
        assert_eq!(
            patches[0]["JsonPatch"]["Operations"],
            serde_json::json!([
                {"value": "Jane", "path": "/Name", "op": "add"},
                {"value": 3, "path": "/Lines/0/Quantity", "op": "add"},
                {"value": null, "path": "/Lines/1", "op": "replace"},
                {"value": "a", "path": "/Tags/-", "op": "add"},
                {"value": "b", "path": "/Tags/-", "op": "add"},
                {"value": "c", "path": "/Tags/-", "op": "add"},
                {"path": "/Tags/0", "op": "remove"},
                {"value": 3, "path": "/Stats/a~1b", "op": "add"},
                {"path": "/Stats/Losses", "op": "remove"},
            ])
        );
        // No JavaScript argument was used.
        assert_eq!(session.advanced().patch_values_count, 0);
    }

    #[test]
    fn falls_back_to_javascript_where_json_patches_dont_fit() {
        let mut session = session_with(SessionPatchBehavior::JsonPatch);
        let advanced = session.advanced();
        // An object value.
        advanced
            .patch("users/1", "Address", &serde_json::json!({"City": "Paris"}))
            .unwrap();
        // A path that isn't a JSON pointer.
        advanced.patch("users/2", "Stats['Wins']", &1).unwrap();
        // remove_all, and an array value.
        advanced
            .patch_array("users/3", "Lines", |lines| {
                lines.remove_all("x", "x.Qty == 0")
            })
            .unwrap();
        advanced
            .patch_array("users/4", "Lines", |lines| lines.push(&[1, 2]))
            .unwrap();
        // A blank key.
        advanced
            .patch_dictionary("users/5", "Stats", |stats| stats.add(" ", &1))
            .unwrap();
        let patches = patches(&mut session);
        let types: Vec<&str> = patches
            .iter()
            .map(|p| p["Type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["PATCH"; 5], "{patches:?}");
        assert_eq!(
            patches[1]["Patch"]["Script"],
            "this.Stats['Wins'] = args.val_1;"
        );
        assert_eq!(
            patches[4]["Patch"]["Script"],
            "this.Stats[\" \"] = args.val_2;"
        );
    }

    #[test]
    fn a_waiting_javascript_patch_keeps_the_document_on_javascript() {
        let mut session = session_with(SessionPatchBehavior::JsonPatch);
        let advanced = session.advanced();
        advanced.patch("users/1", "Name", "Jane").unwrap();
        advanced.increment("users/1", "Visits", &1).unwrap();
        advanced.patch("users/1", "Name", "Joan").unwrap();
        advanced.patch("users/2", "Name", "Jim").unwrap();
        advanced.patch("users/2", "Age", &30).unwrap();
        let patches = patches(&mut session);
        assert_eq!(patches.len(), 3, "{patches:?}");
        assert_eq!(patches[0]["Type"], "JsonPatch");
        assert_eq!(patches[0]["JsonPatch"]["Operations"][0]["value"], "Jane");
        assert_eq!(patches[1]["Type"], "PATCH");
        assert_eq!(
            patches[1]["Patch"]["Script"],
            "this.Visits = this.Visits ? this.Visits + args.val_0 : args.val_0;\nthis.Name = args.val_1;"
        );
        assert_eq!(patches[2]["Type"], "JsonPatch");
        assert_eq!(patches[2]["Id"], "users/2");
        assert_eq!(
            patches[2]["JsonPatch"]["Operations"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
}
