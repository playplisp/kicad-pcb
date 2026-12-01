//! kicad-build spec.json -o board.kicad_pcb: a board from a short spec (outline, parts from `.kicad_mod` files,
//! nets), written so KiCad opens it with every part placed and every pad on its net. Prints what it built as
//! JSON.
use kicad_demos::generate::{build, parse_spec};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (spec_path, out) = match args.as_slice() {
        [s, o, p] if o == "-o" => (s.clone(), PathBuf::from(p)),
        _ => return usage(),
    };
    let text = match std::fs::read_to_string(&spec_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{spec_path}: {e}");
            return ExitCode::from(2);
        }
    };
    // Exit 1 for anything wrong in the spec, 2 for usage and I/O.
    let spec = match parse_spec(&text) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{spec_path}: {e}; nothing was written");
            return ExitCode::from(1);
        }
    };
    let base = Path::new(&spec_path).parent().unwrap_or(Path::new("."));
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (board, built) = match build(&spec, base, &name) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{spec_path}: {e}; nothing was written");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = kicad_pcb::write_board(&board, &out) {
        eprintln!("{}: {e}", out.display());
        return ExitCode::from(2);
    }
    println!("{}", serde_json::to_string_pretty(&built).unwrap());
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: kicad-build <spec.json> -o <board.kicad_pcb>");
    ExitCode::from(2)
}
