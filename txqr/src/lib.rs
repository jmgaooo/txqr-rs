//! Transfer data via animated QR codes.
//!
//! The data is split into frames, each frame becomes one QR code, and the codes are played in
//! a loop so a slow or lossy receiver still reconstructs everything.
//!
//! Two block schemes:
//!
//! * [`fast`] — RaptorQ (RFC 6330). Any `k` received frames reconstruct the payload.
//! * [`compat`] — byte-for-byte `github.com/divan/txqr`, for the original Go CLI and the iOS
//!   reader.
//!
//! ```
//! use txqr::{Decoder, Encoder, Scheme};
//!
//! let frames = Encoder::new(100, Scheme::Fast, 0.5).encode(b"hello world")?;
//! let mut decoder = Decoder::new(Scheme::Fast);
//! let mut done = false;
//! for frame in &frames {
//!     done = decoder.add_frame(frame)?;
//! }
//! assert!(done);
//! assert_eq!(decoder.data(), Some(&b"hello world"[..]));
//! # Ok::<(), txqr::Error>(())
//! ```

#![forbid(unsafe_code)]

mod compat;
mod fast;
mod frame;
mod protocol;

#[cfg(feature = "qr")]
pub mod qr;

pub use protocol::{Decoder, Encoder, Error, Result, Scheme};

#[cfg(feature = "qr")]
pub use qr::QrGifBuilder;
