mod app;
mod settings;

use clap::Parser;
use std::{num::NonZeroUsize, path::PathBuf};

#[derive(Parser, Debug)]
#[command(
    name = "comically",
    about = "comically fast manga & comic optimizer for e-readers",
    version
)]
struct Args {
    /// Optional directory to scan for manga files (defaults to current directory)
    directory: Option<PathBuf>,

    /// Optional output directory (defaults to input {directory}/comically)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// maximum number of comics processed at once
    #[arg(short, long, default_value = "2")]
    jobs: NonZeroUsize,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    app::run(args.directory, args.output, args.jobs)
}
