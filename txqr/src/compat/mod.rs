//! `Compat` scheme: the original `github.com/divan/txqr` Luby transform layout.
//!
//! Frames must stay byte-for-byte identical to the Go encoder, so this module is a literal
//! port: same ideal soliton CDF, same MT19937, same Go `math/rand` draw order, same
//! `sparseMatrix` row bookkeeping. Do not "clean up" the sampling here — the sender and
//! receiver only agree because both consume the same draws in the same order.

mod luby;
mod luby_matrix;
mod rand;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::frame::Frame;
use crate::{Error, Result};
use luby::Partition;
use luby_matrix::LubyMatrix;
use rand::GoRand;

/// The Go encoder always sends twice as many blocks as it has.
pub(crate) const REDUNDANCY: f64 = 2.0;

pub(crate) fn encode(data: &[u8], chunk_len: usize) -> Vec<Vec<u8>> {
    // No CRC here: the payload must stay exactly what the Go sender would emit.
    let text = BASE64.encode(data).into_bytes();
    let total = text.len();

    // The Go encoder panics on an empty payload (solitonDistribution(0) is out of range);
    // a single empty frame is the equivalent that both sides can handle.
    if total == 0 || total < chunk_len {
        return vec![Frame::format(0, chunk_len, total, &text)];
    }

    let count = total.div_ceil(chunk_len);
    let partition = luby::partition(total, count);

    // gofountain repartitions the message into near-equal blocks, so block length is
    // ceil(total/count) or floor(total/count), not chunk_len.
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(count);
    let mut position = 0;
    for i in 0..count {
        let length = if i < partition.num_long {
            partition.len_long
        } else {
            partition.len_short
        };
        blocks.push(text[position..position + length].to_vec());
        position += length;
    }

    let cdf = luby::soliton_distribution(count);
    let mut rng = GoRand::new();
    let frames_len = (count as f64 * REDUNDANCY) as usize;
    let mut frames = Vec::with_capacity(frames_len);
    for code in 0..frames_len {
        let mut block: Vec<u8> = Vec::new();
        for index in luby::pick_indices(&mut rng, count, &cdf, code as i64) {
            block = luby::xor(&block, &blocks[index]);
        }

        frames.push(Frame::format(code as i64, chunk_len, total, &block));
    }

    frames
}

/// Collects Compat frames until gofountain's matrix is determined.
pub(crate) struct Decoder {
    matrix: LubyMatrix,
    rng: GoRand,
    cdf: Vec<f64>,
    blocks: usize,
    partition: Partition,
    total: usize,
}

impl Decoder {
    pub(crate) fn new(total: usize, chunk_len: usize) -> Self {
        let count = total.div_ceil(chunk_len);
        Self {
            matrix: LubyMatrix::new(count),
            rng: GoRand::new(),
            cdf: luby::soliton_distribution(count),
            blocks: count,
            partition: luby::partition(total, count),
            total,
        }
    }

    pub(crate) fn add(&mut self, block_code: usize, payload: &[u8]) {
        let indices = luby::pick_indices(&mut self.rng, self.blocks, &self.cdf, block_code as i64);
        self.matrix.add_equation(indices, payload.to_vec());
    }

    pub(crate) fn chunk_count(&self) -> usize {
        self.blocks
    }

    pub(crate) fn received_chunks(&self) -> usize {
        self.matrix.filled_rows()
    }

    pub(crate) fn is_completed(&self) -> bool {
        self.matrix.is_determined()
    }

    pub(crate) fn assemble(&mut self) -> Result<Vec<u8>> {
        self.matrix.reduce();
        let text = self.matrix.reconstruct(self.total, &self.partition);
        BASE64
            .decode(text)
            .map_err(|_| Error::Integrity("payload is not base64"))
    }
}
