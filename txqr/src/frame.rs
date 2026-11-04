//! Wire frame: `blockCode/chunkLen/total|payload`.
//!
//! Payload bytes are carried verbatim. Go strings and C# `byte[]` both hold arbitrary
//! bytes; the only text boundary is C#'s ZXing.Net QR encoder inside `QrCodec`.

/// A parsed frame borrowing its bytes.
pub struct Frame<'a> {
    /// Which symbol this is: a source block for `code < k`, otherwise a repair block.
    pub block_code: i64,
    /// Payload bytes this frame carries. For `Fast`, RaptorQ's symbol size.
    pub chunk_len: usize,
    /// Transfer length from the header: base64 text for `Compat`, `CRC32(data) + data`
    /// bytes for `Fast`.
    pub total: usize,
    /// The payload itself, as long as the frame carried.
    pub payload: &'a [u8],
    header: &'a [u8],
}

impl<'a> Frame<'a> {
    /// Builds one frame.
    pub fn format(block_code: i64, chunk_len: usize, total: usize, payload: &[u8]) -> Vec<u8> {
        let header = format!("{block_code}/{chunk_len}/{total}|");
        let mut frame = Vec::with_capacity(header.len() + payload.len());
        frame.extend_from_slice(header.as_bytes());
        frame.extend_from_slice(payload);
        frame
    }

    /// Parses a frame, rejecting anything a sender could not have produced.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let bar = bytes.iter().position(|&b| b == b'|')?;
        let (header, payload) = (&bytes[..bar], &bytes[bar + 1..]);

        let mut parts = header.split(|&b| b == b'/');
        let block_code = number(parts.next()?)?;
        let chunk_len = usize::try_from(number(parts.next()?)?).ok()?;
        let total = usize::try_from(number(parts.next()?)?).ok()?;
        if parts.next().is_some() || block_code < 0 || chunk_len == 0 {
            return None;
        }

        Some(Self {
            block_code,
            chunk_len,
            total,
            payload,
            header,
        })
    }

    /// The part of the frame that identifies its block, without the payload.
    pub fn header(&self) -> &'a [u8] {
        self.header
    }
}

fn number(field: &[u8]) -> Option<i64> {
    std::str::from_utf8(field).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let frame = Frame::format(7, 100, 16, b"ARU3Z6XxS7MprQ==");
        assert_eq!(frame, b"7/100/16|ARU3Z6XxS7MprQ==".to_vec());

        let parsed = Frame::parse(&frame).unwrap();
        assert_eq!(
            (parsed.block_code, parsed.chunk_len, parsed.total),
            (7, 100, 16)
        );
        assert_eq!(parsed.payload, b"ARU3Z6XxS7MprQ==");
        assert_eq!(parsed.header(), b"7/100/16");
    }

    #[test]
    fn rejects_malformed_headers() {
        assert!(Frame::parse(b"https://example.com").is_none());
        assert!(Frame::parse(b"0/100|missing-total").is_none());
        assert!(Frame::parse(b"0/100/16/4|x").is_none());
        assert!(Frame::parse(b"0/0/16|x").is_none());
        assert!(Frame::parse(b"-1/100/16|x").is_none());
    }
}
