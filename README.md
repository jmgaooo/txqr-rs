# txqr-rs

[![Crates.io](https://img.shields.io/crates/v/txqr.svg)](https://crates.io/crates/txqr)
[![docs.rs](https://docs.rs/txqr/badge.svg)](https://docs.rs/txqr)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](./LICENSE)

A pure-Rust implementation of data transfer over animated QR codes for air-gapped and unidirectional visual channels, powered by fountain codes.

Inspired by [divan/txqr](https://github.com/divan/txqr). The sender chunks the payload, encodes it with fountain codes, and renders the result as a looping animated GIF. The receiver captures frames via camera or screen grab—**frame order does not matter, and frame loss is tolerated transparently**. The original payload is reconstructed as soon as any sufficient set of frames is collected.

---

## Features

- **Dual Transmission Schemes**:
  - **`Fast` (Default)**: Employs **RaptorQ (RFC 6330)** forward error correction with CRC32 integrity verification. Operates on raw binary data, offering faster decode throughput and near-optimal packet recovery (any $k$ frames reconstruct the payload).
  - **`Compat`**: Byte-for-byte compatible with the original Go implementation (`github.com/divan/txqr`). Replicates the exact Luby Transform (LT) distribution, base64 framing, and Go `math/rand` PRNG sequence. No compression.
- **Optional Compression**: With the `compress` feature (on by default), `Fast` payloads can be deflate-compressed before framing (skipped when the data cannot shrink, such as JPEG or archives) and are unpacked again by the receiver. The marker travels inside the payload, so a receiver needs no matching setting.
- **Modular**:
  - `txqr`: Core engine. QR rendering, scanning, and GIF compilation live under the `qr` feature flag (enabled by default). Disable default features for a lean, zero-graphics protocol codec.
  - `txqr-cli`: Standalone CLI tool (`txqr`) for encoding and decoding files.

---

## Installation

### CLI

Install directly from crates.io:

```bash
cargo install txqr-cli
```

Or build from source:

```bash
git clone https://github.com/fantasyzhjk/txqr-rs.git
cd txqr-rs
cargo install --path txqr-cli
```

---

## CLI Usage

### Encode to an Animated GIF

```bash
# Default: writes <input>.gif
txqr encode payload.bin

# Custom frame rate, module size, and redundancy
txqr encode payload.bin -o transfer.gif --split 120 --fps 5 --redundancy 0.5 --size 350
```

| Flag | Default | Description |
| :--- | :--- | :--- |
| `<INPUT>` | *(Required)* | File to encode |
| `-o, --out` | `<input>.gif` | Output GIF file path |
| `--split` | `100` | Payload bytes per frame (adjusts QR density) |
| `--size` | `300` | Target QR dimension in pixels (width & height) |
| `--fps` | `5` | Animation frames per second |
| `--ecc` | `m` | QR error correction level (`l`, `m`, `q`, `h`) |
| `--redundancy` | `0.5` | Fountain code overhead ratio (e.g. 0.5 adds 50% repair frames) |
| `--compat` | `false` | Emit legacy Go txqr wire format |
| `--compress` | `false` | Deflate-compress the payload before framing |

### Decode from GIF or Image

```bash
# Default: writes <input>.bin
txqr decode transfer.gif -o restored.bin

# Verbose mode: inspect frame-by-frame decoding progress
txqr decode transfer.gif -o restored.bin --verbose

# Decode streams produced by the original Go txqr
txqr decode transfer.gif -o restored.bin --compat
```

---

## Library Usage

Add `txqr` to your `Cargo.toml`:

```toml
[dependencies]
# Full features: QR rendering, recognition, GIF assembly, and payload compression
txqr = "0.1"

# Or pick what you need
# txqr = { version = "0.1", default-features = false, features = ["qr", "compress"] }

# Protocol only (zero image dependencies):
# txqr = { version = "0.1", default-features = false }
```

### 1. Generating an Animated QR GIF

```rust
use txqr::qr::QrGifBuilder;
use txqr::Scheme;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let payload = b"Transfer across physical air-gaps";

    let gif = QrGifBuilder::from_data(payload.to_vec())
        .chunk_len(100)           // Bytes per frame
        .scheme(Scheme::Fast)     // Scheme::Fast or Scheme::Compat
        .redundancy(0.5)          // 50% extra repair frames
        .compressed(true)         // Deflate the payload first (Fast only, needs the feature)
        .fps(5)                   // Animation frame rate
        .size(300)                // Image size in pixels
        .build()?;

    gif.save("transfer.gif")?;
    println!("Generated {} frames", gif.frame_count);
    Ok(())
}
```

### 2. In-Memory Protocol Stream

```rust
use txqr::{Decoder, Encoder, Scheme};

fn main() -> Result<(), txqr::Error> {
    let data = b"Confidential air-gapped message";

    // 1. Encode into fountain wire frames
    let encoder = Encoder::new(64, Scheme::Fast, 0.5).compressed(true);
    let frames = encoder.encode(data)?;

    // 2. Decode frames (tolerates arbitrary reordering and packet loss)
    let mut decoder = Decoder::new(Scheme::Fast);
    let mut completed = false;

    for frame in &frames {
        if decoder.add_frame(frame)? {
            completed = true;
            break;
        }
    }

    assert!(completed);
    assert_eq!(decoder.data(), Some(&data[..]));
    Ok(())
}
```

---

## Wire Format

Every QR frame encapsulates a plain-text header followed by raw binary data:

```text
blockCode/chunkLen/total|payload
```

- `blockCode`: Symbol index (`0..k-1` for source symbols; `k..` for repair symbols in `Fast` mode).
- `chunkLen`: Symbol size in bytes.
- `total`: Total transfer size in bytes (`CRC32(data) + data` for `Fast`; Base64 length for `Compat`).
- `|`: Header delimiter.
- `payload`: Raw binary slice for this frame. With the `compress` feature and `--compress`/`compressed(true)`, the whole transfer payload (before chunking) is deflate-compressed and prefixed with `TQf1` + the original length as 4 little-endian bytes; the receiver unpacks it after reassembly. `Compat` never compresses.

> A compressed stream is not readable by a receiver built without the `compress` feature.

## License

Licensed under the [Apache License, Version 2.0](./LICENSE).
