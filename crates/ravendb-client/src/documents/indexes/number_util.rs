//! Port of `Raven.Client/Documents/Indexes/NumberUtil.cs`: numbers as the strings C# writes
//! into facet ranges (`ToString("G", CultureInfo.InvariantCulture)`).

use crate::documents::queries::parameters::{dotnet_double, dotnet_single};

/// Port of `NumberToString(long)`.
pub(crate) fn long_to_string(number: i64) -> String {
    number.to_string()
}

/// Port of `NumberToString(double)`: .NET's shortest round-trip form (`1.5`, `1E+20`).
pub(crate) fn double_to_string(number: f64) -> String {
    dotnet_double(number)
}

/// Port of `NumberToString(float)`.
pub(crate) fn float_to_string(number: f32) -> String {
    dotnet_single(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_format_like_dotnet_general() {
        assert_eq!(long_to_string(-42), "-42");
        assert_eq!(long_to_string(i64::MAX), "9223372036854775807");
        assert_eq!(double_to_string(1.5), "1.5");
        assert_eq!(double_to_string(10.0), "10");
        assert_eq!(double_to_string(1e20), "1E+20");
        assert_eq!(double_to_string(0.0001), "0.0001");
        assert_eq!(double_to_string(0.00001), "1E-05");
        assert_eq!(float_to_string(0.1), "0.1");
        assert_eq!(float_to_string(1e7), "1E+07");
    }
}
