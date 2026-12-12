//! Port of `Raven.Client/Documents/Indexes/FieldUtil.cs` (internal): the range suffixes of
//! numeric fields (`Age_L_Range`, `Price_D_Range`), used when building queries.

// Nothing in C#'s client calls these helpers either; the port keeps them for parity.
#![cfg_attr(not(test), allow(dead_code))]

use super::RangeType;
use crate::constants::documents::indexing::fields::{
    RANGE_FIELD_SUFFIX, RANGE_FIELD_SUFFIX_DOUBLE, RANGE_FIELD_SUFFIX_LONG,
};
use crate::exceptions::{Error, Result};

/// Port of `GetRangeTypeFromFieldName`.
pub(crate) fn range_type_from_field_name(field_name: &str) -> Result<RangeType> {
    let Some(prefix) = field_name.strip_suffix(RANGE_FIELD_SUFFIX) else {
        return Ok(RangeType::None);
    };
    if prefix.chars().count() < 2 {
        return Ok(RangeType::None);
    }
    match prefix.chars().next_back() {
        Some('L') => Ok(RangeType::Long),
        Some('D') => Ok(RangeType::Double),
        _ => Err(unsupported_suffix()),
    }
}

/// Port of `ApplyRangeSuffixIfNecessary`.
pub(crate) fn apply_range_suffix_if_necessary(
    field_name: &str,
    range_type: &RangeType,
) -> Result<String> {
    if *range_type == RangeType::None {
        return Ok(field_name.to_owned());
    }
    if let Some(prefix) = field_name.strip_suffix(RANGE_FIELD_SUFFIX) {
        return match prefix.chars().next_back() {
            Some('L' | 'D') => Ok(field_name.to_owned()),
            _ => Err(unsupported_suffix()),
        };
    }
    Ok(match range_type {
        RangeType::Long => format!("{field_name}{RANGE_FIELD_SUFFIX_LONG}"),
        _ => format!("{field_name}{RANGE_FIELD_SUFFIX_DOUBLE}"),
    })
}

fn unsupported_suffix() -> Error {
    Error::invalid_operation(format!(
        "Client does not support '{RANGE_FIELD_SUFFIX}' suffix any longer. Please use \
         '{RANGE_FIELD_SUFFIX_LONG}' or '{RANGE_FIELD_SUFFIX_DOUBLE}' suffixes."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_range_types() {
        assert_eq!(range_type_from_field_name("Age").unwrap(), RangeType::None);
        assert_eq!(
            range_type_from_field_name("Age_L_Range").unwrap(),
            RangeType::Long
        );
        assert_eq!(
            range_type_from_field_name("Price_D_Range").unwrap(),
            RangeType::Double
        );
        assert_eq!(
            range_type_from_field_name("L_Range").unwrap(),
            RangeType::None
        );
        assert!(range_type_from_field_name("Age_Range").is_err());
    }

    #[test]
    fn applies_suffixes() {
        assert_eq!(
            apply_range_suffix_if_necessary("Age", &RangeType::Long).unwrap(),
            "Age_L_Range"
        );
        assert_eq!(
            apply_range_suffix_if_necessary("Age", &RangeType::Double).unwrap(),
            "Age_D_Range"
        );
        assert_eq!(
            apply_range_suffix_if_necessary("Age", &RangeType::None).unwrap(),
            "Age"
        );
        assert_eq!(
            apply_range_suffix_if_necessary("Age_D_Range", &RangeType::Long).unwrap(),
            "Age_D_Range"
        );
        assert!(apply_range_suffix_if_necessary("Age_Range", &RangeType::Long).is_err());
    }
}
