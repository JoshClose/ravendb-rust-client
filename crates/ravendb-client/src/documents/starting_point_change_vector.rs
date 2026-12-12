//! Port of `Raven.Client/Documents/StartingPointChangeVector.cs` (7.2).

/// Port of `StartingPointChangeVector`: where a GenAI task starts processing documents.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StartingPointChangeVector(String);

impl StartingPointChangeVector {
    /// Port of `DoNotChange`: keep where an updated task is.
    pub fn do_not_change() -> Self {
        Self::from_change_vector("DoNotChange")
    }

    /// Port of `LastDocument`: only documents changed from now on.
    pub fn last_document() -> Self {
        Self::from_change_vector("LastDocument")
    }

    /// Port of `BeginningOfTime`: every document.
    pub fn beginning_of_time() -> Self {
        Self::from_change_vector("BeginningOfTime")
    }

    /// Port of `From(changeVector)`: documents after `change_vector`.
    pub fn from_change_vector(change_vector: impl Into<String>) -> Self {
        Self(change_vector.into())
    }

    /// Port of `Value`.
    pub fn value(&self) -> &str {
        &self.0
    }
}
