//! kicad-quote board.kicad_pcb: size, layers, holes, parts and manufacturability findings as JSON, with no KiCad.
use kicad_demos::quote::{quote, FabLimits};
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: kicad-quote <board.kicad_pcb>");
        return ExitCode::from(2);
    };
    let board = match kicad_pcb::read_board(path.as_ref()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(2);
        }
    };
    let q = quote(&kicad_pcb::dump(&board), &FabLimits::default());
    println!("{}", serde_json::to_string_pretty(&q).unwrap());
    if q.findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
