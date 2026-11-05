//! Payload compression, applied before the payload is split into frames.
//!
//! A receiver cannot tell compressed bytes from raw ones, so compressed payloads are marked
//! inside the payload itself instead of being a sender/receiver setting that can drift out
//! of sync. Without the `compress` feature both functions pass data through, so callers
//! never have to know which build they got.

use crate::Result;

/// Marks a payload that was compressed before transmission.
#[cfg(feature = "compress")]
const MAGIC: &[u8; 4] = b"TQf1";

/// Magic plus the little-endian original length.
#[cfg(feature = "compress")]
const HEADER_LEN: usize = MAGIC.len() + 4;

/// Compresses `data` at maximum ratio, or returns a copy when that would not pay off.
pub fn pack(data: &[u8]) -> Vec<u8> {
    #[cfg(not(feature = "compress"))]
    {
        data.to_vec()
    }

    #[cfg(feature = "compress")]
    {
        use std::io::Write;

        if looks_random(data) {
            return data.to_vec();
        }

        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        // Writing into a `Vec` cannot fail, and there is nobody to report to if it did:
        // sending raw bytes is always correct.
        if encoder.write_all(data).is_err() {
            return data.to_vec();
        }
        let Ok(compressed) = encoder.finish() else {
            return data.to_vec();
        };

        if compressed.len() + HEADER_LEN >= data.len() {
            return data.to_vec();
        }

        let mut packed = Vec::with_capacity(HEADER_LEN + compressed.len());
        packed.extend_from_slice(MAGIC);
        packed.extend_from_slice(&(data.len() as u32).to_le_bytes());
        packed.extend_from_slice(&compressed);
        packed
    }
}

/// Undoes [`pack`]. Payloads without the magic are returned as they are, so senders that do
/// not compress stay readable.
pub fn unpack(data: &[u8]) -> Result<Vec<u8>> {
    #[cfg(not(feature = "compress"))]
    {
        Ok(data.to_vec())
    }

    #[cfg(feature = "compress")]
    {
        use std::io::Read;

        if data.len() < HEADER_LEN || &data[..MAGIC.len()] != MAGIC {
            return Ok(data.to_vec());
        }

        let mut length = [0u8; 4];
        length.copy_from_slice(&data[MAGIC.len()..HEADER_LEN]);
        let mut out = Vec::with_capacity(u32::from_le_bytes(length) as usize);
        flate2::read::DeflateDecoder::new(&data[HEADER_LEN..])
            .read_to_end(&mut out)
            .map_err(|e| crate::Error::Decompress(e.to_string()))?;
        Ok(out)
    }
}

/// Near-8-bit entropy means deflate will fail on this payload. Checking that first skips the
/// compressor entirely; this is a single pass over a 64 KiB sample.
#[cfg(feature = "compress")]
fn looks_random(data: &[u8]) -> bool {
    const SAMPLE: usize = 64 * 1024;
    let step = (data.len() / SAMPLE).max(1);

    let mut counts = [0u32; 256];
    let mut total = 0u32;
    for byte in data.iter().step_by(step) {
        counts[*byte as usize] += 1;
        total += 1;
    }

    let total = total as f64;
    let mut entropy = 0.0;
    for count in counts {
        if count > 0 {
            let p = count as f64 / total;
            entropy -= p * p.log2();
        }
    }
    entropy > 7.9
}

#[cfg(all(test, feature = "compress"))]
mod tests {
    use super::*;

    #[test]
    fn compresses_repetitive_payloads() {
        let data: Vec<u8> = b"txqr air-gap transfer, line after line.\n"
            .repeat(400)
            .to_vec();
        let packed = pack(&data);
        assert_eq!(&packed[..4], MAGIC);
        assert!(
            packed.len() * 4 < data.len(),
            "packed {} vs {} bytes",
            packed.len(),
            data.len()
        );
        assert_eq!(unpack(&packed).expect("unpack"), data);
    }

    /// Already-compressed payloads must travel verbatim: the size check catches the ones that
    /// cannot shrink (JPEG, media, archives).
    #[test]
    fn leaves_compressed_payloads_alone() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46];
        jpeg.extend((0..65536u32).map(pseudo_random_byte));
        assert_eq!(pack(&jpeg), jpeg);
    }

    /// Random-looking bytes are recognised before deflate runs, not after it wastes time.
    #[test]
    fn detects_random_payloads_cheaply() {
        let random: Vec<u8> = (0..1_000_000u32).map(pseudo_random_byte).collect();
        assert!(looks_random(&random));

        let text = b"fn main() { println!(\"hello\"); }\n".repeat(5000);
        assert!(!looks_random(&text));

        assert_eq!(pack(&random).len(), random.len());
    }

    /// Uncompressed but incompressible data must never come out bigger than it went in.
    #[test]
    fn never_expands_a_payload() {
        let data: Vec<u8> = (0..8192u32).map(pseudo_random_byte).collect();
        assert!(pack(&data).len() <= data.len());
        assert_eq!(unpack(&pack(&data)).expect("unpack"), data);
    }

    /// A payload that is not ours must not be touched by the receiver.
    #[test]
    fn raw_payloads_pass_through_unpack() {
        let raw = b"not compressed at all";
        assert_eq!(unpack(raw).expect("unpack"), raw);
    }

    /// The whole point of putting compression in the library: a compressed transfer still
    /// comes back as the bytes that went in.
    #[test]
    fn compressed_transfer_round_trips() {
        use crate::{Decoder, Encoder, Scheme};

        let data: Vec<u8> = b"line after line of the same thing.\n".repeat(200).to_vec();
        let (frames, packed_len) = Encoder::new(300, Scheme::Fast, 0.5)
            .compressed(true)
            .encode_with_len(&data)
            .expect("encode");
        assert!(packed_len < data.len(), "payload was not compressed");

        let mut decoder = Decoder::new(Scheme::Fast);
        for frame in &frames {
            decoder.add_frame(frame).expect("add frame");
        }
        assert_eq!(decoder.data(), Some(&data[..]));
    }

    /// Compat frames have to stay identical to the Go encoder's, so asking for compression
    /// there must change nothing.
    #[test]
    fn compat_is_never_compressed() {
        use crate::{Encoder, Scheme};

        let data: Vec<u8> = b"line after line of the same thing.\n".repeat(200).to_vec();
        let plain = Encoder::new(100, Scheme::Compat, 0.5)
            .encode(&data)
            .expect("encode");
        let asked = Encoder::new(100, Scheme::Compat, 0.5)
            .compressed(true)
            .encode(&data)
            .expect("encode");
        assert_eq!(plain, asked);
    }

    /// xorshift32: deterministic, and unstructured enough that no compressor can exploit it.
    fn pseudo_random_byte(i: u32) -> u8 {
        let mut x = i.wrapping_mul(2_654_435_761).wrapping_add(0x9E37_79B9) | 1;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x >> 7) as u8
    }
}
