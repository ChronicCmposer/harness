use std::env;
use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(input_path) = args.next() else {
        eprintln!("usage: asset_pack <input> <output>");
        return ExitCode::from(2);
    };
    let Some(output_path) = args.next() else {
        eprintln!("usage: asset_pack <input> <output>");
        return ExitCode::from(2);
    };
    if args.next().is_some() {
        eprintln!("usage: asset_pack <input> <output>");
        return ExitCode::from(2);
    }
    let input = match fs::read(&input_path) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("asset_pack: failed to read {input_path}: {error}");
            return ExitCode::from(1);
        }
    };
    let compressed = match asset_pack::compress(&input) {
        Ok(compressed) => compressed,
        Err(error) => {
            eprintln!("asset_pack: failed to compress {input_path}: {error}");
            return ExitCode::from(1);
        }
    };
    if let Err(error) = fs::write(&output_path, compressed) {
        eprintln!("asset_pack: failed to write {output_path}: {error}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
