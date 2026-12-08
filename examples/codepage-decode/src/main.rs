//! Decode a sequence of decimal bytes using the LFS codepage translation.

use clap::Parser;
use insim_core::string::{codepages, strip_trailing_nul};

#[derive(Debug, Parser)]
#[command(about = "Decode decimal bytes using LFS codepages (no LFS connection needed)")]
struct Args {
    /// Decimal bytes separated by commas or spaces; defaults to the sample sequence.
    #[arg(default_value = "92, 94, 74, 92, 94, 75, 92, 94, 76, 92, 0")]
    bytes: Vec<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let bytes = args
        .bytes
        .iter()
        .flat_map(|arg| arg.split(|c: char| c == ',' || c.is_whitespace()))
        .filter(|part| !part.is_empty())
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()?;

    let decoded = codepages::to_lossy_string(strip_trailing_nul(&bytes));
    println!("Bytes: {bytes:?}");
    println!("Decoded: {decoded}");
    println!("Debug: {decoded:?}");
    Ok(())
}
