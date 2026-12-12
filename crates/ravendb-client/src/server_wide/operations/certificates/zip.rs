//! A minimal reader for the zip archive the server returns for a created client certificate
//! (stored and deflated entries, no encryption, no zip64).

use crate::exceptions::{Error, Result};
use std::io::Read;

const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
const CENTRAL_DIRECTORY_ENTRY: u32 = 0x0201_4b50;
const LOCAL_FILE_HEADER: u32 = 0x0403_4b50;

fn invalid(what: &str) -> Error {
    Error::invalid_argument(format!(
        "The certificate archive is not a valid zip file: {what}"
    ))
}

fn u16_at(data: &[u8], at: usize) -> Result<u16> {
    data.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| invalid("truncated"))
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    data.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| invalid("truncated"))
}

/// The files of the archive, in archive order.
pub(crate) fn entries(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    // The end-of-central-directory record is the last 22 bytes, before an optional comment.
    let eocd = (0..=data.len().saturating_sub(22))
        .rev()
        .find(|&i| u32_at(data, i).is_ok_and(|s| s == END_OF_CENTRAL_DIRECTORY))
        .ok_or_else(|| invalid("no end of central directory"))?;
    let count = usize::from(u16_at(data, eocd + 10)?);
    let mut at = u32_at(data, eocd + 16)? as usize;
    let mut files = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(data, at)? != CENTRAL_DIRECTORY_ENTRY {
            return Err(invalid("bad central directory entry"));
        }
        let method = u16_at(data, at + 10)?;
        let compressed_size = u32_at(data, at + 20)? as usize;
        let size = u32_at(data, at + 24)? as usize;
        let name_length = usize::from(u16_at(data, at + 28)?);
        let extra_length = usize::from(u16_at(data, at + 30)?);
        let comment_length = usize::from(u16_at(data, at + 32)?);
        let local = u32_at(data, at + 42)? as usize;
        let name = data
            .get(at + 46..at + 46 + name_length)
            .ok_or_else(|| invalid("truncated"))?;
        let name = String::from_utf8_lossy(name).into_owned();
        at += 46 + name_length + extra_length + comment_length;

        if u32_at(data, local)? != LOCAL_FILE_HEADER {
            return Err(invalid("bad local file header"));
        }
        let start = local
            + 30
            + usize::from(u16_at(data, local + 26)?)
            + usize::from(u16_at(data, local + 28)?);
        let compressed = data
            .get(start..start + compressed_size)
            .ok_or_else(|| invalid("truncated"))?;
        let content = match method {
            0 => compressed.to_vec(),
            8 => {
                let mut content = Vec::with_capacity(size);
                flate2::read::DeflateDecoder::new(compressed)
                    .read_to_end(&mut content)
                    .map_err(|e| invalid(&e.to_string()))?;
                content
            }
            other => return Err(invalid(&format!("unsupported compression method {other}"))),
        };
        files.push((name, content));
    }
    Ok(files)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// Builds a zip with the given (name, content, deflate) entries.
    pub(crate) fn build(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, content, deflate) in files {
            let data = if *deflate {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                encoder.write_all(content).unwrap();
                encoder.finish().unwrap()
            } else {
                content.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend_from_slice(&LOCAL_FILE_HEADER.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 8]); // time, date, crc
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(content.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&data);

            central.extend_from_slice(&CENTRAL_DIRECTORY_ENTRY.to_le_bytes());
            central.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(content.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let central_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&END_OF_CENTRAL_DIRECTORY.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn reads_stored_and_deflated_entries() {
        let zip = build(&[
            ("a.txt", b"hello", false),
            ("b.txt", b"world world world", true),
        ]);
        let files = entries(&zip).unwrap();
        assert_eq!(files[0], ("a.txt".to_owned(), b"hello".to_vec()));
        assert_eq!(
            files[1],
            ("b.txt".to_owned(), b"world world world".to_vec())
        );
        assert!(entries(b"not a zip").is_err());
        assert!(entries(&zip[..zip.len() - 30]).is_err());
    }
}
