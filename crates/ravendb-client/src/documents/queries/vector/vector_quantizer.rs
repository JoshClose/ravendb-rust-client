//! Port of `VectorQuantizer.cs`: turns `f32` embeddings into the `Int8` and `Binary` forms a
//! vector field stores, for queries that pass quantized embeddings themselves.

/// Port of `VectorQuantizer.ToInt8`: scales each component to `-127..=127` by the largest
/// magnitude, rounding half to even as .NET does, and appends that magnitude as the four
/// little-endian bytes of an `f32`. The result has `raw_embedding.len() + 4` values.
///
/// An embedding whose components are all zero quantizes to zeros (C# throws an
/// `OverflowException` for it; the Node.js and Java clients return zeros as well).
///
/// ```
/// use ravendb_client::documents::queries::vector::vector_quantizer;
///
/// assert_eq!(vector_quantizer::to_int8(&[0.5, -1.5, 2.5, -3.5]), [18, -54, 91, -127, 0, 0, 96, 64]);
/// ```
pub fn to_int8(raw_embedding: &[f32]) -> Vec<i8> {
    let max_component = raw_embedding
        .iter()
        .fold(0f32, |max, value| max.max(value.abs()));
    let mut quantized = Vec::with_capacity(raw_embedding.len() + 4);
    if max_component == 0.0 {
        quantized.resize(raw_embedding.len(), 0);
    } else {
        let scale_factor = 127f32 / max_component;
        quantized.extend(raw_embedding.iter().map(|value| {
            // `Convert.ToSByte(float)`: rounded half to even. The scaled value is within
            // ±127 by construction.
            (value * scale_factor)
                .round_ties_even()
                .clamp(-128.0, 127.0) as i8
        }));
    }
    quantized.extend(max_component.to_le_bytes().map(|byte| byte as i8));
    quantized
}

/// Port of `VectorQuantizer.ToInt1`: one bit per component, set when the component is zero or
/// positive, eight components to a byte with the first in the highest bit. The last byte is
/// padded with zero bits.
///
/// ```
/// use ravendb_client::documents::queries::vector::vector_quantizer;
///
/// assert_eq!(vector_quantizer::to_int1(&[1.0, -2.0, 3.0, -4.0, 5.0, -6.0, 7.0, -8.0, 9.0]), [0xAA, 0x80]);
/// ```
pub fn to_int1(raw_embedding: &[f32]) -> Vec<u8> {
    raw_embedding
        .chunks(8)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .filter(|(_, value)| **value >= 0.0)
                .fold(0u8, |byte, (bit, _)| byte | (0x80 >> bit))
        })
        .collect()
}
