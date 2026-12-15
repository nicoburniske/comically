#![cfg_attr(
    all(target_arch = "arm", target_feature = "neon"),
    feature(stdarch_arm_neon_intrinsics)
)]

mod app;
mod comic;
mod font;
mod panel;
mod pixel;
mod platform;
#[cfg(all(target_arch = "arm", target_feature = "neon"))]
mod simd_arm;

use std::path::PathBuf;

pub struct Cli {
    pub comics_dir: PathBuf,
    pub state_file: Option<PathBuf>,
    pub font_path: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
}

fn main() {
    let mut cli = Cli {
        comics_dir: PathBuf::from("/mnt/us"),
        state_file: None,
        font_path: None,
        width: 1272,
        height: 1696,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dir" => {
                if let Some(val) = args.next() {
                    cli.comics_dir = PathBuf::from(val);
                }
            }
            "--state" => {
                if let Some(val) = args.next() {
                    cli.state_file = Some(PathBuf::from(val));
                }
            }
            "--font" => {
                if let Some(val) = args.next() {
                    cli.font_path = Some(PathBuf::from(val));
                }
            }
            "--size" => {
                if let Some(val) = args.next()
                    && let Some((w, h)) = val.split_once('x')
                {
                    cli.width = w.parse().unwrap_or(cli.width);
                    cli.height = h.parse().unwrap_or(cli.height);
                }
            }
            "-h" | "--help" => {
                println!(
                    "usage: comically-reader [--dir path] [--state file] [--font path] [--size WxH]"
                );
                return;
            }
            _ => {}
        }
    }

    if let Err(err) = platform::run(cli) {
        eprintln!("comically: {err}");
        std::process::exit(1);
    }
}
