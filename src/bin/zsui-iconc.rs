// ZSUI_WINDOWS_CONSOLE_TOOL: build-time icon compiler
//! Converts one validated monochrome SVG into a multi-resolution alpha pack.
use std::{env, fs::OpenOptions, io::Write, path::PathBuf, process::ExitCode};
use zsui::{IconAsset, IconAssetId};

const USAGE: &str = "zsui-iconc INPUT.svg OUTPUT.zim LICENSE [16,20,24,28,32,40,48,64]";

fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if !(3..=4).contains(&args.len()) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let sizes = args
        .get(3)
        .map_or(Some("16,20,24,28,32,40,48,64"), |s| s.to_str());
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let sizes = sizes
            .ok_or("invalid size list")?
            .split(',')
            .map(|s| s.trim().parse::<u16>())
            .collect::<Result<Vec<_>, _>>()?;
        let license = args[2].to_str().ok_or("invalid license text")?;
        let source = IconAsset::from_svg_file(IconAssetId(0), &input, license)?;
        let pack = source.to_mask_pack(&sizes)?;
        // Never truncate an input file or an existing generated asset.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)?;
        file.write_all(&pack)?;
        file.flush()?;
        println!(
            "{} layers, {} bytes, {}",
            sizes.len(),
            pack.len(),
            output.display()
        );
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("icon compilation failed: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
