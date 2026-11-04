//! `Fast` scheme: RaptorQ (RFC 6330) fountain code.
//!
//! Codes `0..k-1` are the source symbols, `k..` are repair symbols. Any `k` independent
//! symbols reconstruct the payload, so a lost frame costs nothing as long as enough others
//! arrive.
//!
//! This is this project's own layout (the Go protocol lives in [`crate::compat`]), so it is
//! specified by this file. Another implementation has to match these frames, which means
//! matching `raptorq`'s symbol generation.
//!
//! The transfer object is `CRC32(data) + data`, fed to RaptorQ as raw bytes (no base64).
//! Each frame payload is the pure `symbol` data. The encoding symbol id (ESI) lives in the
//! frame header's `block_code`, serving both as packet identification for RaptorQ and as
//! the unique key for the decoder's duplicate filter.
//! The rest of RaptorQ's control block (the OTI: transfer length, symbol size, block counts)
//! is derivable from the frame header the protocol already carries — `total` is the transfer
//! length and `chunkLen` the symbol size — so it is not repeated in every frame.

use raptorq::{Encoder, ObjectTransmissionInformation, PayloadId};

use crate::frame::Frame;
use crate::{Error, Result};

/// The RaptorQ transmission parameters, derived from the frame header.
///
/// `chunk_len` is the symbol size. RaptorQ rounds down to its alignment (8).
pub(crate) fn config(total: usize, chunk_len: usize) -> ObjectTransmissionInformation {
    ObjectTransmissionInformation::with_defaults(
        total as u64,
        chunk_len.max(1).min(u16::MAX as usize) as u16,
    )
}

/// Splits a payload into Fast frames.
pub(crate) fn encode(data: &[u8], max_symbol: usize, redundancy: f64) -> Result<Vec<Vec<u8>>> {
    let crc = crc32fast::hash(data);
    let mut envelope = Vec::with_capacity(data.len() + 4);
    envelope.extend_from_slice(&crc.to_be_bytes());
    envelope.extend_from_slice(data);

    let total = envelope.len();

    // RaptorQ rounds the symbol size down to its alignment (8), so a budget of 100 becomes 96.
    let encoder_config = config(total, max_symbol);
    let symbol_len = encoder_config.symbol_size() as usize;

    let encoder = Encoder::new(&envelope, encoder_config);
    let block = encoder
        .get_block_encoders()
        .first()
        .ok_or(Error::Integrity("raptorq produced no source block"))?;

    let source = block.source_packets();
    if source.is_empty() {
        return Err(Error::Integrity("raptorq produced no source symbols"));
    }

    let repairs = ((source.len() as f64 * redundancy).ceil() as u32).max(1);
    let mut packets = source;
    packets.extend(block.repair_packets(0, repairs));

    let mut frames = Vec::with_capacity(packets.len());
    for packet in packets {
        // The frame header identifies the packet: RaptorQ keeps all packets in one source
        // block, so block_code carries the encoding symbol id.
        let block_code = packet.payload_id().encoding_symbol_id() as i64;
        frames.push(Frame::format(block_code, symbol_len, total, packet.data()));
    }

    Ok(frames)
}

/// Collects Fast frames until RaptorQ can reconstruct the payload.
pub(crate) struct Decoder {
    decoder: raptorq::Decoder,
    decoded: Option<Vec<u8>>,
    total: usize,
}

impl Decoder {
    pub(crate) fn new(total: usize, chunk_len: usize) -> Self {
        Self {
            decoder: raptorq::Decoder::new(config(total, chunk_len)),
            decoded: None,
            total,
        }
    }

    pub(crate) fn add(&mut self, block_code: usize, payload: &[u8]) {
        if self.decoded.is_some() || payload.is_empty() || block_code >= 16_777_216 {
            return;
        }

        let packet = raptorq::EncodingPacket::new(
            PayloadId::new(0, block_code as u32),
            payload.to_vec(),
        );
        self.decoded = self.decoder.decode(packet);
    }

    pub(crate) fn is_completed(&self) -> bool {
        self.decoded.is_some()
    }

    pub(crate) fn assemble(&mut self) -> Result<Vec<u8>> {
        let mut envelope = self.decoded.take().ok_or(Error::Incomplete)?;
        envelope.truncate(self.total);
        if envelope.len() < 4 {
            return Err(Error::Integrity("payload too short to carry a CRC32"));
        }

        let expected = u32::from_be_bytes([envelope[0], envelope[1], envelope[2], envelope[3]]);
        if crc32fast::hash(&envelope[4..]) != expected {
            return Err(Error::Integrity(
                "payload CRC32 mismatch (wrong block scheme or corrupted frames)",
            ));
        }

        envelope.drain(..4);
        Ok(envelope)
    }
}
