//! Does the QR layer preserve a whole txqr frame, header included?

#![cfg(feature = "qr")]

use image::DynamicImage;

#[test]
fn frame_header_survives_qr_round_trip() {
    // A real frame: header, '|', then the 4-byte payload id and a symbol with NUL bytes.
    let frame = b"0/100/6672|\x00\x00\x00\x00tQx5/wABAgkKCwwNDg8".to_vec();

    let matrix = txqr::qr::encode(&frame, txqr::qr::ErrorCorrection::M).unwrap();
    let scale = 4u32;
    let canvas = matrix.len() as u32 * scale;
    let img = txqr::qr::render(&matrix, scale, canvas);
    let (gray, w, h) = txqr::qr::to_grayscale(&DynamicImage::ImageLuma8(img));

    let out = txqr::qr::decode(&gray, w, h).expect("decode failed");
    assert_eq!(
        out,
        frame,
        "frame changed: {:?} vs {:?}",
        String::from_utf8_lossy(&out[..16.min(out.len())]),
        String::from_utf8_lossy(&frame[..16])
    );
}
