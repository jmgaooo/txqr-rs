//! `Fast` is this project's own layout, specified by `fast/mod.rs` and backed by RaptorQ.
//! Its transfer object is `CRC32(data) + data`, fed to RaptorQ as raw bytes.
//!
//! Two kinds of check live here:
//!
//! * properties — any `k` frames reconstruct the payload, repairs substitute for loss;
//! * agreement with the C# implementation — `testdata/fast/*.bin` are written by the C# tests
//!   and read here, because a fountain code that only agrees with itself is useless.
//!
//! `compat_golden.rs` still pins Compat against the Go encoder byte-for-byte.

use std::fs;
use std::path::PathBuf;

use txqr::{Decoder, Encoder, Scheme};

const GOLDEN: [(&str, usize, usize, u32); 4] = [
    ("f30_100.bin", 30, 100, 1),
    ("f2048_100.bin", 2048, 100, 7),
    ("f10240_300.bin", 10240, 300, 3),
    ("f10240_800.bin", 10240, 800, 5),
];

fn golden_data(size: usize, seed: u32) -> Vec<u8> {
    (0..size)
        .map(|i| ((i * i * 7 + i * 13 + seed as usize) & 0xFF) as u8)
        .collect()
}

/// Splits a frame header into `(block_code, chunk_len, total)`.
fn header(frame: &[u8]) -> (usize, usize, usize) {
    let bar = frame.iter().position(|&b| b == b'|').unwrap();
    let text = std::str::from_utf8(&frame[..bar]).unwrap();
    let mut parts = text.split('/').map(|part| part.parse().unwrap());
    (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    )
}

fn read_golden(file: &str) -> Vec<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/Txqr.Tests/testdata/fast")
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
fn fast_frames_are_identical_to_the_csharp_encoder() {
    // The cross-language gate: RaptorQ is a spec, but the framing, padding and symbol sizing
    // around it are ours, and the two ports must agree on every byte.
    for (file, size, chunk_len, seed) in GOLDEN {
        let expected = read_golden(file);
        let actual = Encoder::new(chunk_len, Scheme::Fast, 0.5)
            .encode(&golden_data(size, seed))
            .unwrap();

        assert_eq!(expected.len(), actual.len(), "{file}: frame count differs");
        for (index, (expected, actual)) in expected.iter().zip(&actual).enumerate() {
            assert!(expected == actual, "{file}: frame {index} differs");
        }
    }
}

#[test]
fn fast_decodes_the_csharp_golden_streams() {
    for (file, size, _chunk_len, seed) in GOLDEN {
        let mut decoder = Decoder::new(Scheme::Fast);
        let mut completed = false;
        for frame in &read_golden(file) {
            if decoder.add_frame(frame).unwrap() {
                completed = true;
                break;
            }
        }

        assert!(completed, "{file}: golden stream did not complete");
        assert_eq!(
            decoder.data(),
            Some(&golden_data(size, seed)[..]),
            "{file}: wrong payload"
        );
    }
}

/// Feeds `frames` through a decoder, skipping the ones `skip` rejects.
fn decode(frames: &[Vec<u8>], skip: impl Fn(usize) -> bool) -> Option<Vec<u8>> {
    let mut decoder = Decoder::new(Scheme::Fast);
    for (index, frame) in frames.iter().enumerate() {
        if skip(index) {
            continue;
        }

        if decoder.add_frame(frame).unwrap() {
            return decoder.data().map(<[u8]>::to_vec);
        }
    }

    None
}

#[test]
fn round_trips_at_every_practical_split() {
    for (size, split) in [
        (0usize, 100usize),
        (1, 100),
        (30, 100),
        (2048, 100),
        (10240, 300),
    ] {
        let data = golden_data(size, 5);
        let frames = Encoder::new(split, Scheme::Fast, 0.5)
            .encode(&data)
            .unwrap();
        assert_eq!(
            decode(&frames, |_| false).as_deref(),
            Some(&data[..]),
            "size {size} split {split}"
        );
    }
}

#[test]
fn repairs_absorb_frame_loss() {
    // The property that makes a fountain code worth using, and the one the old Fast
    // implementation silently lacked: lost source frames are replaced by repair frames.
    //
    // Deterministic on purpose. Random loss at 30% regularly dips below the number of source
    // symbols RaptorQ needs, which would test the loss budget rather than the repair path.
    let data = golden_data(4096, 9);
    let frames = Encoder::new(100, Scheme::Fast, 0.5).encode(&data).unwrap();

    let is_source = |frame: &[u8]| {
        let (code, chunk, total) = header(frame);
        code < total.div_ceil(chunk)
    };
    let sources = frames.iter().filter(|frame| is_source(frame)).count();
    assert!(
        sources > 4,
        "expected a multi-source transfer, got {sources} source frames"
    );

    // Keep every other source frame, keep all repairs: the repairs have to carry the rest.
    let mut seen = 0usize;
    let half = sources / 2;
    let skip: Vec<bool> = frames
        .iter()
        .map(|frame| {
            if !is_source(frame) {
                return false;
            }

            seen += 1;
            seen <= half
        })
        .collect();
    let dropped = skip.iter().filter(|skip| **skip).count();
    assert_eq!(dropped, half, "should drop {half} source frames");

    assert_eq!(
        decode(&frames, |index| skip[index]).as_deref(),
        Some(&data[..]),
        "{dropped} of {sources} source frames lost, repairs did not cover them"
    );
}

#[test]
fn every_frame_carries_one_symbol_size() {
    // The QR canvas and the frame header both assume a single frame size.
    let frames = Encoder::new(100, Scheme::Fast, 0.5)
        .encode(&golden_data(3000, 1))
        .unwrap();
    let sizes: std::collections::BTreeSet<usize> = frames
        .iter()
        .map(|frame| {
            let bar = frame.iter().position(|&b| b == b'|').unwrap();
            frame.len() - bar - 1
        })
        .collect();
    assert_eq!(sizes.len(), 1, "frames disagree on payload size: {sizes:?}");
}

#[test]
fn the_two_schemes_produce_different_streams() {
    // Guards against a copy-paste that silently routes Fast through the Compat encoder.
    let data = golden_data(2048, 7);
    let fast = Encoder::new(100, Scheme::Fast, 0.5).encode(&data).unwrap();
    let compat = Encoder::new(100, Scheme::Compat, 2.0)
        .encode(&data)
        .unwrap();

    assert_ne!(
        fast[0], compat[0],
        "frame 0 identical: CRC32 envelope vs plain base64"
    );
    assert_ne!(
        fast.len(),
        compat.len(),
        "Fast and Compat send different frame counts"
    );
}

#[test]
fn a_wrong_scheme_fails_instead_of_returning_garbage() {
    let data = golden_data(2048, 7);

    // Fast frames through the Compat decoder: the LT decode yields non-base64 text.
    let fast_frames = Encoder::new(100, Scheme::Fast, 0.5).encode(&data).unwrap();
    let mut compat = Decoder::new(Scheme::Compat);
    let mut tolerated = true;
    for frame in &fast_frames {
        if let Ok(true) = compat.add_frame(frame) {
            tolerated = compat.data() == Some(&data[..]);
            break;
        }
    }
    assert!(
        tolerated,
        "Compat decoder accepted Fast frames and produced a wrong payload"
    );
}
