//! How sessions find changed entities (ADR-0001). Not a C# convention: C# always compares
//! every tracked entity with its snapshot.

/// How a session decides which tracked entities to serialize and compare with their
/// snapshots in `save_changes`, `has_changes` and `what_changed` (ADR-0001).
///
/// ```
/// use ravendb_client::DocumentConventions;
/// use ravendb_client::documents::conventions::ChangeTracking;
///
/// let conventions = DocumentConventions::builder()
///     .change_tracking(ChangeTracking::FullDiff)
///     .build()?;
/// assert_eq!(conventions.change_tracking(), ChangeTracking::FullDiff);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeTracking {
    /// Only entities borrowed mutably (`Doc::write`, `Doc::modify`) or whose metadata was
    /// changed since the last save are serialized and compared (the default). The cost of a
    /// save follows the number of changed entities. Changes made through interior mutability
    /// inside the entity (a `Cell`, a shared `Mutex`) aren't seen, and an untouched entity
    /// whose stored document lacks fields the type has isn't rewritten.
    #[default]
    DirtyFlags,
    /// Every tracked entity is serialized and compared with its snapshot each time, as C#
    /// does: about 3 to 4 µs per tracked document per call.
    FullDiff,
}
