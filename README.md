# txqr-rs

Fast and robust data transfer over animated QR codes (visual / air-gap channel) in Rust, powered by fountain codes.

Inspired by [divan/txqr](https://github.com/divan/txqr). The sender splits data into chunks, encodes them into an endless fountain stream of QR codes, and renders them into a looping GIF animation. The receiver scans frames through a camera or image stream — **no matter where the receiver starts or how many frames are dropped, receiving any sufficient subset of frames reconstructs the original data losslessly.**

---

## Features

- **Dual Encoding Schemes**:
  - **`Fast` (Default)**: Uses **RaptorQ (RFC 6330)** fountain code with CRC32 integrity check. Raw binary payload, significantly faster decoding, and near-optimal recovery (any $k$ packets reconstruct the data).
  - **`Compat`**: Byte-for-byte compatible with the original Go implementation (`github.com/divan/txqr`) and iOS reader. Uses Luby Transform (LT) codes, Go-compatible MT19937 PRNG draws, and Base64 encoding.
- **High Visual Robustness**:
  - Uses single byte-mode QR code segments to prevent text encoding mangling across different decoders.
  - Generates looping GIFs with an explicit 256-entry palette to prevent row-bit drift in decoders like SkiaSharp.
- **Modular Architecture**:
  - `txqr`: Core protocol and fountain codecs. The `qr` feature (enabled by default) includes QR generation, recognition, and GIF output. Disable it for a lightweight protocol-only engine without image dependencies.
  - `txqr-cli`: Ready-to-use CLI binary for encoding and decoding files.

---

## Installation

### Install CLI from Source

```bash
git clone https://github.com/fantasyzhjk/txqr-rs.git
cd txqr-rs
cargo install --path txqr-cli
```

Or build release binaries manually:

```bash
cargo build --release
# Binary will be in target/release/txqr
```

---

## CLI Usage

### 1. Encode a file to an animated GIF (`encode`)

```bash
# Basic: writes <input>.gif
txqr encode myfile.bin

# Customize output, chunk size, frame rate, and redundancy
txqr encode myfile.bin -o transfer.gif --split 120 --fps 5 --redundancy 0.5 --size 350
```

**Options**:

| Option | Default | Description |
| :--- | :--- | :--- |
| `<INPUT>` | *(Required)* | File to encode and transmit |
| `-o, --out` | `<input>.gif` | Output animated GIF path |
| `--split` | `100` | Payload bytes per frame (higher = denser QR code) |
| `--size` | `300` | Target QR image width and height in pixels |
| `--fps` | `5` | Animated GIF frames per second |
| `--ecc` | `m` | QR error correction level (`l`, `m`, `q`, `h`) |
| `--redundancy` | `0.5` | Repair frames ratio (`0.5` generates 50% extra repair frames) |
| `--compat` | `false` | Use original Go txqr block layout for legacy readers |

### 2. Decode from an animated GIF or image (`decode`)

```bash
# Basic: writes <input>.bin
txqr decode transfer.gif -o restored.bin

# Print per-frame scanning progress
txqr decode transfer.gif -o restored.bin --verbose

# Decode a stream produced by the original Go txqr
txqr decode transfer.gif -o restored.bin --compat
```

---

## Library Usage

Add `txqr` to your `Cargo.toml`:

```toml
[dependencies]
# Includes QR rendering, recognition, and GIF assembly (default)
txqr = "0.1"

# Or protocol only (no image/QR dependencies):
# txqr = { version = "0.1", default-features = false }
```

### Example 1: Generate an Animated QR GIF

```rust
use txqr::qr::QrGifBuilder;
use txqr::Scheme;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = b"Hello from an air-gapped machine!";

    let gif = QrGifBuilder::from_data(data.to_vec())
        .chunk_len(100)           // Payload bytes per frame
        .scheme(Scheme::Fast)     // Scheme::Fast or Scheme::Compat
        .redundancy(0.5)          // 50% extra repair frames
        .fps(5)                   // 5 frames per second
        .size(300)                // 300x300 pixels
        .build()?;

    gif.save("transfer.gif")?;
    println!("Saved GIF with {} frames", gif.frame_count);
    Ok(())
}
```

### Example 2: In-Memory Protocol Stream (No Image Dependencies)

```rust
use txqr::{Decoder, Encoder, Scheme};

fn main() -> Result<(), txqr::Error> {
    let payload = b"Visual channel packet payload";

    // 1. Encode into wire frames
    let encoder = Encoder::new(64, Scheme::Fast, 0.5);
    let frames = encoder.encode(payload)?;

    // 2. Decode from frames (can arrive out-of-order or with dropped packets)
    let mut decoder = Decoder::new(Scheme::Fast);
    let mut completed = false;

    for frame in &frames {
        if decoder.add_frame(frame)? {
            completed = true;
            break;
        }
    }

    assert!(completed);
    assert_eq!(decoder.data(), Some(&payload[..]));
    Ok(())
}
```

---

## Wire Format

Each frame payload encoded inside a QR code uses the following text header:

```text
blockCode/chunkLen/total|payload
```

- `blockCode`: Symbol index (`0..k-1` for source symbols, `k..` for repair symbols in `Fast` mode).
- `chunkLen`: Symbol / chunk byte size.
- `total`: Total length of the transfer object (`CRC32(data) + data` for `Fast`; Base64 length for `Compat`).
- `|`: Header-payload separator delimiter.
- `payload`: Raw binary slice for that block.

---

## License

This project is licensed under the [Apache-2.0 License](./LICENSE).
