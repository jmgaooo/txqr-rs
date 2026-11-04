//! Acceptance gate: Compat has to stay byte-for-byte identical to `github.com/divan/txqr`.
//!
//! The golden files under `tests/Txqr.Tests/testdata/compat` were produced by that library
//! (Go 1.27, gofountain as pinned in its go.mod) and are the only thing pinning the wire
//! format down. File layout: `TXQRGOLD`, `u32 LE` frame count, then `u32 LE` length + bytes
//! per frame.

use std::fs;
use std::path::PathBuf;

use txqr::{Decoder, Encoder, Scheme};

const GOLDEN: [(&str, usize, usize, u32); 4] = [
    ("g10_100.bin", 10, 100, 1),
    ("g2048_100.bin", 2048, 100, 7),
    ("g2048_512.bin", 2048, 512, 11),
    ("g10240_800.bin", 10240, 800, 3),
];

/// Mirror of the Go golden generator's payload: `data[i] = (i*i*7 + i*13 + seed) & 0xFF`.
fn golden_data(size: usize, seed: u32) -> Vec<u8> {
    (0..size)
        .map(|i| ((i * i * 7 + i * 13 + seed as usize) & 0xFF) as u8)
        .collect()
}

fn read_golden(file: &str) -> Vec<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/Txqr.Tests/testdata/compat")
        .join(file);
    let raw = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));

    assert_eq!(
        &raw[..8],
        b"TXQRGOLD",
        "{}: not a golden file",
        path.display()
    );
    let count = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
    let mut frames = Vec::with_capacity(count);
    let mut position = 12;
    for i in 0..count {
        let length = u32::from_le_bytes(raw[position..position + 4].try_into().unwrap()) as usize;
        position += 4;
        frames.push(raw[position..position + length].to_vec());
        position += length;
        assert!(
            position <= raw.len(),
            "{}: frame {i} runs past the end",
            path.display()
        );
    }

    frames
}

#[test]
fn compat_frames_are_identical_to_the_go_encoder() {
    for (file, size, chunk_len, seed) in GOLDEN {
        let expected = read_golden(file);
        let actual = Encoder::new(chunk_len, Scheme::Compat, 2.0)
            .encode(&golden_data(size, seed))
            .unwrap();

        assert_eq!(expected.len(), actual.len(), "{file}: frame count differs");
        for (index, (expected, actual)) in expected.iter().zip(&actual).enumerate() {
            assert!(expected == actual, "{file}: frame {index} differs");
        }
    }
}

#[test]
fn compat_decodes_frame_streams_produced_by_go() {
    for (file, size, chunk_len, seed) in GOLDEN {
        let frames = read_golden(file);
        let mut decoder = Decoder::new(Scheme::Compat);
        let mut completed = false;
        for frame in &frames {
            if decoder.add_frame(frame).unwrap() {
                completed = true;
                break;
            }
        }

        assert!(
            completed,
            "{file} ({chunk_len}): golden stream did not complete"
        );
        assert_eq!(
            decoder.data(),
            Some(&golden_data(size, seed)[..]),
            "{file}: wrong payload"
        );
    }
}
