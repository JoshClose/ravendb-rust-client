//! Port of `Raven.Client.Documents.RavenVector<T>` (RavenDB 7.2): an embedding stored in a
//! document in the server's vector form.

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

/// The property a vector is written under (C#'s `Constants.Naming.VectorPropertyName`).
pub(crate) const VECTOR_PROPERTY_NAME: &str = "@vector";

/// Port of `RavenVector<T>`: an embedding that the server stores as a vector instead of a
/// JSON array, which takes less space and is read faster by vector indexes.
///
/// It is written as `{"@vector": [...]}` (as C#'s converter writes it outside the blittable
/// format) and read back from the same shape. Use it as a field of a document, and pass one
/// to a vector search (it converts into a
/// [`VectorEmbeddingValue`](crate::documents::queries::vector::VectorEmbeddingValue)).
/// `T` is a number type: C# allows `float`, `double`, `decimal`, `Half`, and the 8- to 64-bit
/// integers.
///
/// ```
/// use ravendb_client::documents::RavenVector;
///
/// let vector = RavenVector::from(vec![0.5f32, -0.25]);
/// assert_eq!(serde_json::to_string(&vector).unwrap(), r#"{"@vector":[0.5,-0.25]}"#);
/// let back: RavenVector<f32> = serde_json::from_str(r#"{"@vector":[0.5,-0.25]}"#).unwrap();
/// assert_eq!(back, vector);
/// assert_eq!(back.len(), 2);
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RavenVector<T> {
    /// Port of `Embedding`: the values.
    pub embedding: Vec<T>,
}

impl<T> RavenVector<T> {
    /// Port of `RavenVector(IEnumerable<T> embedding)`.
    pub fn new(embedding: impl IntoIterator<Item = T>) -> Self {
        Self {
            embedding: embedding.into_iter().collect(),
        }
    }
}

impl<T> From<Vec<T>> for RavenVector<T> {
    /// Port of the implicit conversion from `T[]`.
    fn from(embedding: Vec<T>) -> Self {
        Self { embedding }
    }
}

impl<T: Clone> From<&[T]> for RavenVector<T> {
    fn from(embedding: &[T]) -> Self {
        Self {
            embedding: embedding.to_vec(),
        }
    }
}

impl<T, const N: usize> From<[T; N]> for RavenVector<T> {
    fn from(embedding: [T; N]) -> Self {
        Self {
            embedding: embedding.into(),
        }
    }
}

impl<T> Deref for RavenVector<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.embedding
    }
}

impl<T> DerefMut for RavenVector<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.embedding
    }
}

impl<T> IntoIterator for RavenVector<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.embedding.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a RavenVector<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.embedding.iter()
    }
}

impl<T: Serialize> Serialize for RavenVector<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(VECTOR_PROPERTY_NAME, &self.embedding)?;
        map.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for RavenVector<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct VectorVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for VectorVisitor<T> {
            type Value = RavenVector<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(r#"a vector ({"@vector": [...]})"#)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut embedding = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == VECTOR_PROPERTY_NAME {
                        embedding = Some(map.next_value::<Vec<T>>()?);
                    } else {
                        map.next_value::<de::IgnoredAny>()?;
                    }
                }
                embedding
                    .map(RavenVector::from)
                    .ok_or_else(|| de::Error::missing_field(VECTOR_PROPERTY_NAME))
            }
        }

        deserializer.deserialize_map(VectorVisitor(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_like_csharps_converter() {
        let vector = RavenVector::new([1i8, -2, 127]);
        assert_eq!(
            serde_json::to_value(&vector).unwrap(),
            serde_json::json!({"@vector": [1, -2, 127]})
        );
        let empty: RavenVector<f64> = serde_json::from_str(r#"{"@vector":[]}"#).unwrap();
        assert!(empty.is_empty());
        assert!(serde_json::from_str::<RavenVector<f32>>("[1.0]").is_err());
        assert!(serde_json::from_str::<RavenVector<f32>>("{}").is_err());
        let mut vector = RavenVector::from(&[1.5f64, 2.5][..]);
        vector[0] = 0.5;
        assert_eq!(
            (&vector).into_iter().copied().collect::<Vec<_>>(),
            [0.5, 2.5]
        );
    }
}
