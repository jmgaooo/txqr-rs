//! The wire frame and the front end that routes to one of the two schemes.

use std::borrow::Cow;
use std::collections::HashSet;

use thiserror::Error;

use crate::compress;
use crate::frame::Frame;
use crate::{compat, fast};

/// How payload blocks are laid out on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scheme {
    /// RaptorQ (RFC 6330). Any `k` received frames reconstruct the payload.
    #[default]
    Fast,
    /// Luby transform code, byte-for-byte identical to `github.com/divan/txqr`.
    Compat,
}

/// Decoder and encoder failures.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Error {
    #[error("chunk length must be greater than zero")]
    InvalidChunkLen,
    #[error("not a txqr frame")]
    BadFrame,
    #[error("frame parameters changed mid-transfer")]
    ParamsChanged,
    #[error("{0}")]
    Integrity(&'static str),
    #[error("transfer is not complete")]
    Incomplete,
    #[error("payload decompression failed: {0}")]
    Decompress(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Splits data into frames to be displayed in a loop.
pub struct Encoder {
    chunk_len: usize,
    scheme: Scheme,
    redundancy: f64,
    compressed: bool,
}

impl Encoder {
    /// `chunk_len` is the payload byte budget per frame; `redundancy` is Fast-only, the repair
    /// frames per source frame.
    pub fn new(chunk_len: usize, scheme: Scheme, redundancy: f64) -> Self {
        Self {
            chunk_len,
            scheme,
            redundancy,
            compressed: false,
        }
    }

    /// Compress the payload before framing. Ignored for [`Scheme::Compat`], whose output has
    /// to stay byte-for-byte the Go encoder's. No-op without the `compress` feature.
    pub fn compressed(mut self, compressed: bool) -> Self {
        self.compressed = compressed;
        self
    }

    pub fn encode(&self, data: &[u8]) -> Result<Vec<Vec<u8>>> {
        self.encode_with_len(data).map(|(frames, _)| frames)
    }

    /// [`encode`](Self::encode), plus how many bytes the frames actually carry after
    /// compression.
    pub fn encode_with_len(&self, data: &[u8]) -> Result<(Vec<Vec<u8>>, usize)> {
        if self.chunk_len == 0 {
            return Err(Error::InvalidChunkLen);
        }

        // Compat is byte-for-byte the Go output by definition, so it is never repacked.
        let payload: Cow<[u8]> = match self.scheme {
            Scheme::Fast if self.compressed => Cow::Owned(compress::pack(data)),
            _ => Cow::Borrowed(data),
        };

        let frames = match self.scheme {
            Scheme::Fast => fast::encode(&payload, self.chunk_len, self.redundancy),
            Scheme::Compat => Ok(compat::encode(&payload, self.chunk_len)),
        };
        Ok((frames?, payload.len()))
    }
}

enum Engine {
    Fast(fast::Decoder),
    // Boxed: the Compat matrix is far larger and this is created once per transfer.
    Compat(Box<compat::Decoder>),
}

impl Engine {
    fn new(scheme: Scheme, total: usize, chunk_len: usize) -> Self {
        match scheme {
            Scheme::Fast => Self::Fast(fast::Decoder::new(total, chunk_len)),
            Scheme::Compat => Self::Compat(Box::new(compat::Decoder::new(total, chunk_len))),
        }
    }

    fn add(&mut self, code: usize, payload: &[u8]) {
        match self {
            Self::Fast(engine) => engine.add(code, payload),
            Self::Compat(engine) => engine.add(code, payload),
        }
    }

    fn is_completed(&self) -> bool {
        match self {
            Self::Fast(engine) => engine.is_completed(),
            Self::Compat(engine) => engine.is_completed(),
        }
    }

    fn assemble(&mut self) -> Result<Vec<u8>> {
        match self {
            Self::Fast(engine) => engine.assemble(),
            Self::Compat(engine) => engine.assemble(),
        }
    }
}

/// Rebuilds the payload from frames of either scheme.
pub struct Decoder {
    scheme: Scheme,
    seen: HashSet<Vec<u8>>,
    engine: Option<Engine>,
    chunk_len: usize,
    total: usize,
    data: Option<Vec<u8>>,
}

impl Decoder {
    pub fn new(scheme: Scheme) -> Self {
        Self {
            scheme,
            seen: HashSet::new(),
            engine: None,
            chunk_len: 0,
            total: 0,
            data: None,
        }
    }

    pub fn data(&self) -> Option<&[u8]> {
        self.data.as_deref()
    }

    /// Number of source blocks the transfer is split into.
    pub fn chunk_count(&self) -> usize {
        match &self.engine {
            Some(Engine::Fast(_)) => self.total.div_ceil(self.chunk_len.max(1)),
            Some(Engine::Compat(engine)) => engine.chunk_count(),
            None => 0,
        }
    }

    /// Source blocks known so far.
    pub fn received_chunks(&self) -> usize {
        match &self.engine {
            Some(Engine::Fast(engine)) => {
                if engine.is_completed() {
                    self.chunk_count()
                } else {
                    self.seen.len().min(self.chunk_count())
                }
            }
            Some(Engine::Compat(engine)) => engine.received_chunks(),
            None => 0,
        }
    }

    /// Feeds one frame. Returns `true` once the payload is complete.
    pub fn add_frame(&mut self, frame: &[u8]) -> Result<bool> {
        if self.data.is_some() {
            return Ok(true);
        }

        let frame = Frame::parse(frame).ok_or(Error::BadFrame)?;

        if !self.seen.insert(frame.header().to_vec()) {
            return Ok(false);
        }

        match &self.engine {
            None => {
                self.chunk_len = frame.chunk_len;
                self.total = frame.total;

                if self.total == 0 {
                    self.data = Some(Vec::new());
                    return Ok(true);
                }

                self.engine = Some(Engine::new(self.scheme, self.total, self.chunk_len));
            }
            Some(_) if frame.chunk_len != self.chunk_len || frame.total != self.total => {
                return Err(Error::ParamsChanged);
            }
            Some(_) => {}
        }

        let code = usize::try_from(frame.block_code).map_err(|_| Error::BadFrame)?;
        let engine = self.engine.as_mut().ok_or(Error::Incomplete)?;
        engine.add(code, frame.payload);

        if !engine.is_completed() {
            return Ok(false);
        }

        self.data = Some(compress::unpack(&engine.assemble()?)?);
        Ok(true)
    }
}
