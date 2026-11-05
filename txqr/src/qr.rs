//! QR generation, recognition and animated GIF output.
//!
//! [`QrGifBuilder`] is the shortcut from data to GIF. The free functions here are the
//! primitives it is built from, and the decode path the CLI uses.

use qrcode::bits::Bits;
use thiserror::Error;

pub use qrcode::EcLevel as ErrorCorrection;

/// Renders one frame as a module matrix (`true` = dark), without a quiet zone.
///
/// The payload goes in as bytes, so no text encoding is involved and a frame carrying
/// repair-block bytes above 0x7F cannot be mangled by the encoder.
///
/// The frame is written as a **single byte-mode segment**. The crate's default mode picking
/// splits it, because a txqr header (`0/100/47|`) is pure alphanumeric while the payload is
/// arbitrary bytes: ZXing then returns only the byte segments from `ByteSegments` and a
/// foreign decoder silently loses the header. One segment costs a few bits and is readable
/// by every conforming decoder.
pub fn encode(frame: &[u8], ec: ErrorCorrection) -> Result<Vec<Vec<bool>>, QrError> {
    let code = byte_mode_code(frame, ec)?;
    let width = code.width();
    let colors = code.to_colors();
    Ok((0..width)
        .map(|y| {
            colors[y * width..(y + 1) * width]
                .iter()
                .map(|&c| c == qrcode::types::Color::Dark)
                .collect()
        })
        .collect())
}

/// Builds a QR whose data is one byte-mode segment, at the smallest version that holds it.
fn byte_mode_code(frame: &[u8], ec: ErrorCorrection) -> Result<qrcode::QrCode, QrError> {
    for number in 1..=40i16 {
        let version = qrcode::Version::Normal(number);
        let mut bits = Bits::new(version);
        if bits.push_byte_data(frame).is_err() {
            // The version's length indicator cannot express this size; try the next.
            continue;
        }

        // `with_bits` expects a finished stream: terminator plus padding to capacity.
        if bits.push_terminator(ec).is_err() {
            continue;
        }

        if let Ok(code) = qrcode::QrCode::with_bits(bits, ec) {
            return Ok(code);
        }
    }

    Err(QrError::TooLong)
}

/// Draws a matrix on a square canvas, scaled by `scale` pixels per module and centred.
pub fn render(matrix: &[Vec<bool>], scale: u32, canvas: u32) -> image::GrayImage {
    let modules = matrix.len() as u32;
    let drawn = modules * scale;
    let offset = (canvas.saturating_sub(drawn)) / 2;

    image::GrayImage::from_fn(canvas, canvas, |x, y| {
        let module_x = x.saturating_sub(offset) / scale;
        let module_y = y.saturating_sub(offset) / scale;
        let dark = x >= offset
            && y >= offset
            && module_x < modules
            && module_y < modules
            && matrix[module_y as usize][module_x as usize];
        image::Luma([if dark { 0x00 } else { 0xFF }])
    })
}

/// Writes frames as one looping animated GIF.
pub fn write_gif(
    path: &std::path::Path,
    frames: &[image::GrayImage],
    delay_ms: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let delay_centiseconds = (delay_ms / 10).clamp(1, u16::MAX as u32) as u16;
    std::fs::write(path, gif_bytes(frames, delay_centiseconds)?)?;
    Ok(())
}

/// Assembles rendered frames into one looping GIF in memory.
///
/// The palette is declared as a full 256-entry table on purpose. `image`'s encoder minimises
/// it to a 1-bit table for a black-and-white image, which is legal GIF but reads back wrong in
/// some decoders (SkiaSharp mis-scales the row bit width and the scanlines drift). An explicit
/// 8-bit table is what every decoder agrees on, at 768 bytes per file.
fn gif_bytes(frames: &[image::GrayImage], delay_centiseconds: u16) -> Result<Vec<u8>, QrError> {
    let (width, height) = frames
        .first()
        .map(|frame| (frame.width() as u16, frame.height() as u16))
        .unwrap_or((0, 0));

    // Index 0 is black, index 1 is white; the remaining entries pad the table to 256.
    let mut palette = vec![0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF];
    palette.resize(256 * 3, 0);

    let mut bytes = Vec::new();
    {
        let mut encoder =
            gif::Encoder::new(&mut bytes, width, height, &palette).map_err(|_| QrError::Image)?;
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .map_err(|_| QrError::Image)?;

        let mut buffer = Vec::new();
        for frame in frames {
            buffer.clear();
            buffer.extend(frame.as_raw().iter().map(|&luma| u8::from(luma != 0)));
            let gif_frame = gif::Frame {
                width,
                height,
                delay: delay_centiseconds,
                buffer: std::borrow::Cow::Borrowed(&buffer),
                ..gif::Frame::default()
            };

            encoder
                .write_frame(&gif_frame)
                .map_err(|_| QrError::Image)?;
        }
    }

    Ok(bytes)
}

/// Finds and reads a QR code in an 8-bit grayscale image.
pub fn decode(grayscale: &[u8], width: u32, height: u32) -> Result<Vec<u8>, QrError> {
    let mut image =
        rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, |x, y| {
            grayscale[y * width as usize + x]
        });

    let grids = image.detect_grids();
    let grid = grids.first().ok_or(QrError::NotFound)?;

    // decode_to writes the raw data bytes; `decode` would go through String::from_utf8 and
    // reject binary payloads (Fast's frames carry arbitrary bytes), which are not valid UTF-8.
    let mut content = Vec::new();
    grid.decode_to(&mut content)
        .map_err(|_| QrError::Unreadable)?;
    Ok(content)
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum QrError {
    #[error("frame does not fit a QR code")]
    TooLong,
    #[error("no QR code in the image")]
    NotFound,
    #[error("QR code found but not readable")]
    Unreadable,
    #[error("image could not be read")]
    Image,
    #[error("no frames to render")]
    NoFrames,
    #[error("invalid option: {0}")]
    InvalidOption(&'static str),
    #[error(transparent)]
    Protocol(#[from] crate::Error),
}

/// Renders an image as 8-bit grayscale for the QR reader.
pub fn to_grayscale(image: &image::DynamicImage) -> (Vec<u8>, u32, u32) {
    let luma = image.to_luma8();
    let (width, height) = (luma.width(), luma.height());
    (luma.into_raw(), width, height)
}

/// Every frame of a GIF, or the single frame of any other still image.
pub fn read_frames(path: &std::path::Path) -> Result<Vec<image::DynamicImage>, QrError> {
    use image::AnimationDecoder;

    let bytes = std::fs::read(path).map_err(|_| QrError::Image)?;
    if image::guess_format(&bytes).map_err(|_| QrError::Image)? != image::ImageFormat::Gif {
        return Ok(vec![
            image::load_from_memory(&bytes).map_err(|_| QrError::Image)?,
        ]);
    }

    let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&bytes))
        .map_err(|_| QrError::Image)?
        .into_frames()
        .collect_frames()
        .map_err(|_| QrError::Image)?;
    Ok(frames
        .into_iter()
        .map(image::Frame::into_buffer)
        .map(image::DynamicImage::ImageRgba8)
        .collect())
}

/// Chainable builder for the whole data → animated GIF pipeline.
///
/// Pick the input you already have — raw bytes, pre-split frames, or QR module matrices —
/// tune what you need, then [`build`](Self::build). Every option defaults to the CLI value.
///
/// ```
/// use txqr::qr::QrGifBuilder;
///
/// let gif = QrGifBuilder::from_data(b"hello world".to_vec())
///     .chunk_len(100)
///     .size(500)
///     .fps(5)
///     .build()?;
/// assert!(gif.frame_count > 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct QrGifBuilder {
    input: Input,
    chunk_len: usize,
    scheme: crate::Scheme,
    redundancy: f64,
    compressed: bool,
    error_correction: ErrorCorrection,
    size: u32,
    quiet_zone: u32,
    fps: u32,
    delay_centiseconds: Option<u16>,
}

enum Input {
    Data(Vec<u8>),
    Frames(Vec<Vec<u8>>),
    Matrices(Vec<Vec<Vec<bool>>>),
}

impl QrGifBuilder {
    fn new(input: Input) -> Self {
        Self {
            input,
            chunk_len: 100,
            scheme: crate::Scheme::Fast,
            redundancy: 0.5,
            compressed: false,
            error_correction: ErrorCorrection::M,
            size: 300,
            quiet_zone: 4,
            fps: 5,
            delay_centiseconds: None,
        }
    }

    /// Encodes raw bytes: split into frames, QR each frame, render the GIF.
    pub fn from_data(data: impl Into<Vec<u8>>) -> Self {
        Self::new(Input::Data(data.into()))
    }

    /// QR-encodes pre-split frame payloads (as produced by [`crate::Encoder`]).
    pub fn from_frames(frames: Vec<Vec<u8>>) -> Self {
        Self::new(Input::Frames(frames))
    }

    /// Renders already-QR-encoded module matrices, skipping chunking and QR encoding.
    pub fn from_matrices(matrices: Vec<Vec<Vec<bool>>>) -> Self {
        Self::new(Input::Matrices(matrices))
    }

    /// Payload bytes per frame (the QR capacity budget). Default 100.
    pub fn chunk_len(mut self, chunk_len: usize) -> Self {
        self.chunk_len = chunk_len;
        self
    }

    /// [`crate::Scheme::Fast`] (default) or [`crate::Scheme::Compat`] for old readers.
    pub fn scheme(mut self, scheme: crate::Scheme) -> Self {
        self.scheme = scheme;
        self
    }

    /// Repair frames per source frame (Fast only). Default 0.5.
    pub fn redundancy(mut self, redundancy: f64) -> Self {
        self.redundancy = redundancy;
        self
    }

    /// Compress raw data before framing (Fast only, ignored for [`crate::Scheme::Compat`]).
    /// Default off; the flag does nothing without the `compress` feature or when the payload
    /// cannot shrink.
    pub fn compressed(mut self, compressed: bool) -> Self {
        self.compressed = compressed;
        self
    }

    /// QR error correction level. Default [`ErrorCorrection::M`].
    pub fn error_correction(mut self, error_correction: ErrorCorrection) -> Self {
        self.error_correction = error_correction;
        self
    }

    /// Target canvas edge in pixels; the actual canvas adapts to whole modules. Default 300.
    pub fn size(mut self, size: u32) -> Self {
        self.size = size;
        self
    }

    /// White border in modules around the QR. Default 4 (the QR spec minimum).
    pub fn quiet_zone(mut self, quiet_zone: u32) -> Self {
        self.quiet_zone = quiet_zone;
        self
    }

    /// Animation speed. Default 5 fps (20 centiseconds per frame).
    pub fn fps(mut self, fps: u32) -> Self {
        self.fps = fps;
        self.delay_centiseconds = None;
        self
    }

    /// Overrides [`fps`](Self::fps) with an exact per-frame delay in 1/100 s (minimum 2).
    pub fn delay_centiseconds(mut self, delay_centiseconds: u16) -> Self {
        self.delay_centiseconds = Some(delay_centiseconds);
        self
    }

    /// Runs the whole pipeline and returns the finished GIF with its rendering facts.
    pub fn build(self) -> Result<QrGif, QrError> {
        self.validate()?;

        let matrices = match self.input {
            Input::Data(data) => {
                let frames = crate::Encoder::new(self.chunk_len, self.scheme, self.redundancy)
                    .compressed(self.compressed)
                    .encode(&data)
                    .map_err(QrError::Protocol)?;
                frames
                    .iter()
                    .map(|frame| encode(frame, self.error_correction))
                    .collect::<Result<Vec<_>, _>>()?
            }
            Input::Frames(frames) => frames
                .iter()
                .map(|frame| encode(frame, self.error_correction))
                .collect::<Result<Vec<_>, _>>()?,
            Input::Matrices(matrices) => matrices,
        };

        let modules = matrices.iter().map(Vec::len).max().unwrap_or(0) as u32;
        if modules == 0 {
            return Err(QrError::NoFrames);
        }

        // One square canvas for every frame so the loop never resizes.
        let scale = (self.size / (modules + 2 * self.quiet_zone)).max(1);
        let canvas = (modules + 2 * self.quiet_zone) * scale;
        let delay = self
            .delay_centiseconds
            .unwrap_or((100 / self.fps) as u16)
            .max(2);

        let rendered: Vec<_> = matrices
            .iter()
            .map(|matrix| render(matrix, scale, canvas))
            .collect();
        let bytes = gif_bytes(&rendered, delay)?;

        Ok(QrGif {
            bytes,
            canvas,
            scale,
            delay_centiseconds: delay,
            frame_count: matrices.len(),
        })
    }

    fn validate(&self) -> Result<(), QrError> {
        if self.chunk_len == 0 {
            return Err(QrError::InvalidOption(
                "chunk length must be greater than zero",
            ));
        }
        if self.size == 0 {
            return Err(QrError::InvalidOption("size must be greater than zero"));
        }
        if self.fps == 0 {
            return Err(QrError::InvalidOption("fps must be greater than zero"));
        }
        if !self.redundancy.is_finite() || self.redundancy < 0.0 {
            return Err(QrError::InvalidOption(
                "redundancy must be a finite, non-negative number",
            ));
        }
        if matches!(self.delay_centiseconds, Some(delay) if delay < 2) {
            return Err(QrError::InvalidOption(
                "delay must be at least 2 centiseconds",
            ));
        }

        Ok(())
    }
}

/// A finished animated GIF plus the facts the renderer decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrGif {
    /// The complete GIF file.
    pub bytes: Vec<u8>,
    /// Actual canvas edge in pixels (square).
    pub canvas: u32,
    /// Pixels per QR module.
    pub scale: u32,
    /// Per-frame delay in 1/100 s as written to the file.
    pub delay_centiseconds: u16,
    /// Number of frames in the animation.
    pub frame_count: usize,
}

impl QrGif {
    /// Writes the GIF to `path`.
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        std::fs::write(path, &self.bytes)
    }
}

/// Scans a GIF or still image and returns the payload, or `None` if the stream never completed.
pub fn decode_file(path: &std::path::Path) -> Result<Option<Vec<u8>>, QrError> {
    decode_file_with(path, crate::Scheme::Fast)
}

/// Same as [`decode_file`], for a specific scheme.
pub fn decode_file_with(
    path: &std::path::Path,
    scheme: crate::Scheme,
) -> Result<Option<Vec<u8>>, QrError> {
    let mut decoder = crate::Decoder::new(scheme);

    for image in read_frames(path)? {
        let (grayscale, width, height) = to_grayscale(&image);
        let Ok(frame) = decode(&grayscale, width, height) else {
            continue;
        };

        match decoder.add_frame(&frame) {
            Ok(true) => return Ok(decoder.data().map(<[u8]>::to_vec)),
            Ok(false) | Err(crate::Error::BadFrame) => {}
            Err(error) => return Err(QrError::Protocol(error)),
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(payload: &[u8]) {
        let matrix = encode(payload, ErrorCorrection::M).unwrap();
        let rendered = render(&matrix, 4, matrix.len() as u32 * 4);

        // A quiet zone is what a real scan relies on; add it the way the CLI does.
        let (width, height) = (rendered.width() + 32, rendered.height() + 32);
        let mut padded = image::GrayImage::from_pixel(width, height, image::Luma([0xFF]));
        image::imageops::overlay(&mut padded, &rendered, 16, 16);

        let (grayscale, width, height) = to_grayscale(&image::DynamicImage::ImageLuma8(padded));
        assert_eq!(decode(&grayscale, width, height).unwrap(), payload);
    }

    #[test]
    fn round_trips_ascii_payloads() {
        round_trip(b"0/100/16|ARU3Z6XxS7MprQ==");
    }

    #[test]
    fn round_trips_binary_repair_blocks() {
        // Frame payloads are arbitrary bytes: bytes above 0x7F are expected, not an error.
        let payload: Vec<u8> = (0..200u16).map(|i| (i % 256) as u8).collect();
        round_trip(&payload);
    }

    #[test]
    fn reports_missing_codes() {
        let blank = vec![0xFFu8; 100 * 100];
        assert_eq!(decode(&blank, 100, 100), Err(QrError::NotFound));
    }

    #[test]
    fn writes_gifs_that_read_back() {
        let matrix = encode(b"0/100/16|ARU3Z6XxS7MprQ==", ErrorCorrection::M).unwrap();
        let canvas = matrix.len() as u32 * 4;
        let frames = [render(&matrix, 4, canvas), render(&matrix, 4, canvas)];
        let path = std::env::temp_dir().join("txqr-qr-test.gif");

        write_gif(&path, &frames, 200).unwrap();

        // Reading it back is the only check that matters: the QR scan depends on it.
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..6], b"GIF89a");
        assert_eq!(bytes[10] & 0x80, 0x80, "expected a global colour table");
        assert_ne!(
            bytes[10] & 0x70,
            0x00,
            "global colour table must not be 1-bit"
        );

        let decoded = image::load_from_memory(&bytes).unwrap();
        let (grayscale, width, height) = to_grayscale(&decoded);
        assert_eq!(
            decode(&grayscale, width, height).unwrap(),
            b"0/100/16|ARU3Z6XxS7MprQ=="
        );
        let _ = std::fs::remove_file(&path);
    }
}
