//! `txqr` — transfer data via animated QR codes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use txqr::qr::{self, ErrorCorrection, QrGifBuilder};
use txqr::{Decoder, Scheme};

#[derive(Parser)]
#[command(version, about = "Transfer data via animated QR codes")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write an animated GIF of QR frames
    Encode(EncodeArgs),
    /// Reconstruct data from a photo or GIF
    Decode(DecodeArgs),
}

#[derive(Args)]
struct EncodeArgs {
    /// File to send
    input: PathBuf,
    /// Output GIF (default: <input>.gif)
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Payload bytes per frame
    #[arg(long, default_value_t = 100)]
    split: usize,
    /// Target QR image size in pixels
    #[arg(long, default_value_t = 300)]
    size: u32,
    /// Animation frames per second
    #[arg(long, default_value_t = 5)]
    fps: u32,
    /// QR error correction level
    #[arg(long, value_enum, default_value_t = Ecc::M)]
    ecc: Ecc,
    /// Repair frames per source frame
    #[arg(long, default_value_t = 0.5)]
    redundancy: f64,
    /// Use the original Go txqr block layout (for old readers)
    #[arg(long)]
    compat: bool,
    /// Deflate-compress the payload before framing (ignored with --compat)
    #[arg(long)]
    compress: bool,
}

#[derive(Args)]
struct DecodeArgs {
    /// Image or GIF to scan
    input: PathBuf,
    /// Output file (default: <input>.bin)
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Decode a stream produced by the original Go txqr
    #[arg(long)]
    compat: bool,
    /// Print per-frame progress
    #[arg(long)]
    verbose: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Ecc {
    L,
    M,
    Q,
    H,
}

impl From<Ecc> for ErrorCorrection {
    fn from(ecc: Ecc) -> Self {
        match ecc {
            Ecc::L => Self::L,
            Ecc::M => Self::M,
            Ecc::Q => Self::Q,
            Ecc::H => Self::H,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Encode(args) => encode(args),
        Command::Decode(args) => decode(args),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn encode(args: EncodeArgs) -> Result<(), Box<dyn std::error::Error>> {
    let output = args.out.unwrap_or_else(|| args.input.with_extension("gif"));
    let data = fs::read(&args.input)?;
    let size = data.len();

    let gif = QrGifBuilder::from_data(data)
        .chunk_len(args.split)
        .scheme(if args.compat {
            Scheme::Compat
        } else {
            Scheme::Fast
        })
        .redundancy(args.redundancy)
        .compressed(args.compress)
        .error_correction(args.ecc.into())
        .size(args.size)
        .fps(args.fps)
        .build()?;

    gif.save(&output)?;
    eprintln!(
        "wrote {}: {} bytes, {} frames, {}x{} px ({} px/module), {} ms/frame",
        output.display(),
        size,
        gif.frame_count,
        gif.canvas,
        gif.canvas,
        gif.scale,
        u32::from(gif.delay_centiseconds) * 10
    );
    Ok(())
}

fn decode(args: DecodeArgs) -> Result<(), Box<dyn std::error::Error>> {
    let output = args.out.unwrap_or_else(|| args.input.with_extension("bin"));
    let scheme = if args.compat {
        Scheme::Compat
    } else {
        Scheme::Fast
    };

    // `--verbose` wants the per-frame trace, which the shortcut does not expose.
    if args.verbose {
        return decode_verbose(&args.input, &output, scheme);
    }

    match qr::decode_file_with(&args.input, scheme)? {
        Some(data) => {
            fs::write(&output, &data)?;
            eprintln!("wrote {}: {} bytes", output.display(), data.len());
            Ok(())
        }
        None => Err("stream did not complete".into()),
    }
}

fn decode_verbose(
    input: &Path,
    output: &Path,
    scheme: Scheme,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut decoder = Decoder::new(scheme);
    let mut scanned = 0usize;

    for image in qr::read_frames(input)? {
        scanned += 1;
        let (grayscale, width, height) = qr::to_grayscale(&image);

        let frame = match qr::decode(&grayscale, width, height) {
            Ok(frame) => frame,
            Err(qr::QrError::NotFound) => {
                eprintln!("frame {scanned}: no QR code");
                continue;
            }
            Err(error) => return Err(error.into()),
        };

        match decoder.add_frame(&frame) {
            Ok(true) => {
                let data = decoder.data().unwrap_or_default();
                fs::write(output, data)?;
                eprintln!(
                    "wrote {}: {} bytes from {scanned} image frames",
                    output.display(),
                    data.len()
                );
                return Ok(());
            }
            Ok(false) => {
                eprintln!(
                    "frame {scanned}: {}/{} chunks",
                    decoder.received_chunks(),
                    decoder.chunk_count()
                );
            }
            Err(txqr::Error::BadFrame) => eprintln!("frame {scanned}: not a txqr frame"),
            Err(error) => return Err(error.into()),
        }
    }

    Err(format!(
        "incomplete: {}/{} chunks from {scanned} image frames",
        decoder.received_chunks(),
        decoder.chunk_count()
    )
    .into())
}
