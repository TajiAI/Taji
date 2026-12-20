//! `taji-lay-indicators <taji-rustc dir> <out dir> <indicator.rs>...`: each file's module laid in the out dir under the
//! name a kernel beside that bundle looks it up by ([`taji_script::lay`]), what `stage.sh` lays in a package's
//! `indicators/` for a kernel it cannot run.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [bundle, out, files @ ..] = args.as_slice() else {
        eprintln!("usage: taji-lay-indicators <taji-rustc dir> <out dir> <indicator.rs>...");
        return ExitCode::from(2);
    };
    for file in files {
        let laid = std::fs::read_to_string(file)
            .map_err(|e| e.to_string())
            .and_then(|source| taji_script::lay(bundle, &source, out));
        if let Err(e) = laid {
            eprintln!("taji-lay-indicators: {}: {e}", file.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
