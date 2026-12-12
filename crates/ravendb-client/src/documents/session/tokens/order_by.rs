//! Port of `OrderByToken.cs`.

use super::write_field;
use crate::documents::session::{NullsOrdering, OrderingType};

/// Port of `OrderByToken`: a field of `order by`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OrderByToken {
    field_name: String,
    descending: bool,
    sorter_name: Option<String>,
    ordering: OrderingType,
    nulls: NullsOrdering,
    is_method_field: bool,
    /// Whether C# has a `NullsOrdering` overload for the ordering: a field with an ordering
    /// type, or a spatial distance (not score, random or a custom sorter).
    accepts_nulls: bool,
}

impl OrderByToken {
    fn method(field_name: String, descending: bool) -> Self {
        Self {
            field_name,
            descending,
            sorter_name: None,
            ordering: OrderingType::String,
            nulls: NullsOrdering::Default,
            is_method_field: true,
            accepts_nulls: false,
        }
    }

    fn distance(field_name: String, descending: bool) -> Self {
        Self {
            accepts_nulls: true,
            ..Self::method(field_name, descending)
        }
    }

    /// Port of `OrderByToken.Random`.
    pub(crate) fn random() -> Self {
        Self::method("random()".to_owned(), false)
    }

    /// Port of `OrderByToken.ScoreAscending`.
    pub(crate) fn score_ascending() -> Self {
        Self::method("score()".to_owned(), false)
    }

    /// Port of `OrderByToken.ScoreDescending`.
    pub(crate) fn score_descending() -> Self {
        Self::method("score()".to_owned(), true)
    }

    /// Port of `OrderByToken.CreateRandom(seed)`.
    pub(crate) fn create_random(seed: &str) -> Self {
        Self::method(format!("random('{}')", seed.replace('\'', "''")), false)
    }

    /// Port of `CreateDistanceAscending`/`CreateDistanceDescending` with a point.
    pub(crate) fn create_distance_point(
        field_name: &str,
        latitude_parameter: &str,
        longitude_parameter: &str,
        round_factor_parameter: Option<&str>,
        descending: bool,
    ) -> Self {
        let round = round_factor_parameter
            .map(|p| format!(", ${p}"))
            .unwrap_or_default();
        Self::distance(
            format!(
                "spatial.distance({field_name}, spatial.point(${latitude_parameter}, ${longitude_parameter}){round})"
            ),
            descending,
        )
    }

    /// Port of `CreateDistanceAscending`/`CreateDistanceDescending` with a WKT shape.
    pub(crate) fn create_distance_wkt(
        field_name: &str,
        shape_wkt_parameter: &str,
        round_factor_parameter: Option<&str>,
        descending: bool,
    ) -> Self {
        let round = round_factor_parameter
            .map(|p| format!(", ${p}"))
            .unwrap_or_default();
        Self::distance(
            format!("spatial.distance({field_name}, spatial.wkt(${shape_wkt_parameter}){round})"),
            descending,
        )
    }

    /// Port of `CreateAscending`/`CreateDescending` with a sorter name.
    pub(crate) fn create_with_sorter(
        field_name: String,
        sorter_name: String,
        descending: bool,
    ) -> Self {
        Self {
            field_name,
            descending,
            sorter_name: Some(sorter_name),
            ordering: OrderingType::String,
            nulls: NullsOrdering::Default,
            is_method_field: false,
            accepts_nulls: false,
        }
    }

    /// Port of `CreateAscending`/`CreateDescending` with an ordering type.
    pub(crate) fn create(field_name: String, ordering: OrderingType, descending: bool) -> Self {
        Self {
            field_name,
            descending,
            sorter_name: None,
            ordering,
            nulls: NullsOrdering::Default,
            is_method_field: false,
            accepts_nulls: true,
        }
    }

    /// The `NullsOrdering` argument of C#'s overloads, set after the fact. `false` (nothing
    /// changes) for orderings C# has no such overload for.
    pub(crate) fn set_nulls(&mut self, nulls: NullsOrdering) -> bool {
        if !self.accepts_nulls {
            return false;
        }
        self.nulls = nulls;
        true
    }

    /// Port of `WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        if self.sorter_name.is_some() {
            writer.push_str("custom(");
        }
        write_field(writer, &self.field_name);
        if let Some(sorter) = &self.sorter_name {
            writer.push_str(", '");
            writer.push_str(sorter);
            writer.push_str("')");
        } else {
            match self.ordering {
                OrderingType::Long => writer.push_str(" as long"),
                OrderingType::Double => writer.push_str(" as double"),
                OrderingType::AlphaNumeric => writer.push_str(" as alphaNumeric"),
                OrderingType::String => {}
            }
        }
        if self.descending {
            writer.push_str(" desc");
        }
        match self.nulls {
            NullsOrdering::First => writer.push_str(" nulls first"),
            NullsOrdering::Last => writer.push_str(" nulls last"),
            NullsOrdering::Default => {}
        }
    }
}
