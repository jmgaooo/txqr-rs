//! The builder is the one-call path from data to animated GIF.

#![cfg(feature = "qr")]

use std::fs;
use std::path::{Path, PathBuf};

use txqr::qr::{self, ErrorCorrection, QrGifBuilder};
use txqr::{Decoder, Encoder, Scheme};

fn payload(size: usize, seed: u32) -> Vec<u8> {
    let mut state = seed;
    (0..size)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("txqr-builder-{}-{name}.gif", std::process::id()))
}

fn decode_gif(path: &Path) -> Option<Vec<u8>> {
    let mut decoder = Decoder::new(Scheme::Fast);
    for image in qr::read_frames(path).unwrap() {
        let (grayscale, width, height) = qr::to_grayscale(&image);
        let Ok(frame) = qr::decode(&grayscale, width, height) else {
            continue;
        };

        if decoder.add_frame(&frame).unwrap() {
            return decoder.data().map(<[u8]>::to_vec);
        }
    }

    None
}

#[test]
fn from_data_round_trips_through_a_gif() {
    let data = payload(1024, 7);
    let gif = QrGifBuilder::from_data(data.clone())
        .chunk_len(150)
        .size(300)
        .fps(5)
        .build()
        .unwrap();

    assert!(
        gif.canvas <= 300,
        "canvas {} exceeds the target",
        gif.canvas
    );
    assert_eq!(gif.delay_centiseconds, 20);
    assert!(gif.frame_count > 1);

    let path = temp_path("from-data");
    gif.save(&path).unwrap();
    let decoded = decode_gif(&path);
    fs::remove_file(&path).ok();

    assert_eq!(decoded.as_deref(), Some(&data[..]));
}

#[test]
fn from_frames_skips_chunking_and_round_trips() {
    let data = payload(500, 3);
    let frames = Encoder::new(80, Scheme::Fast, 0.5).encode(&data).unwrap();
    let gif = QrGifBuilder::from_frames(frames.clone())
        .error_correction(ErrorCorrection::M)
        .build()
        .unwrap();

    assert_eq!(gif.frame_count, frames.len());

    let path = temp_path("from-frames");
    gif.save(&path).unwrap();
    let decoded = decode_gif(&path);
    fs::remove_file(&path).ok();

    assert_eq!(decoded.as_deref(), Some(&data[..]));
}

#[test]
fn from_matrices_renders_what_it_is_given() {
    let matrices = vec![
        qr::encode(b"hello", ErrorCorrection::M).unwrap(),
        qr::encode(b"world", ErrorCorrection::M).unwrap(),
    ];

    let gif = QrGifBuilder::from_matrices(matrices)
        .size(21)
        .build()
        .unwrap();

    assert_eq!(gif.frame_count, 2);
    // A canvas below one module per pixel clamps the scale to 1.
    assert_eq!(gif.scale, 1);
}

#[test]
fn delay_overrides_fps() {
    let gif = QrGifBuilder::from_data(vec![0u8; 10])
        .fps(5)
        .delay_centiseconds(50)
        .build()
        .unwrap();

    assert_eq!(gif.delay_centiseconds, 50);
}

#[test]
fn invalid_options_fail_instead_of_rendering() {
    assert!(
        QrGifBuilder::from_data(vec![0u8; 10])
            .chunk_len(0)
            .build()
            .is_err()
    );
    assert!(
        QrGifBuilder::from_data(vec![0u8; 10])
            .size(0)
            .build()
            .is_err()
    );
    assert!(
        QrGifBuilder::from_data(vec![0u8; 10])
            .fps(0)
            .build()
            .is_err()
    );
    assert!(
        QrGifBuilder::from_data(vec![0u8; 10])
            .delay_centiseconds(1)
            .build()
            .is_err()
    );
    assert!(
        QrGifBuilder::from_data(vec![0u8; 10])
            .redundancy(f64::NAN)
            .build()
            .is_err()
    );
    assert!(QrGifBuilder::from_frames(Vec::new()).build().is_err());
    assert!(QrGifBuilder::from_matrices(Vec::new()).build().is_err());
}
