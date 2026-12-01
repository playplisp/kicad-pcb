//! kicad-batch edits.csv board.kicad_pcb... (-o out.kicad_pcb | --in-place) [--dry-run]: apply a spreadsheet of
//! edits (fields such as LCSC numbers, net names, net classes) to boards with no KiCad. Prints what changed as
//! JSON. Every row must match something, or nothing is written.
use kicad_demos::batch::{apply, parse_csv};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let (mut out, mut in_place, mut dry) = (None, false, false);
    let mut pos = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" => match args.next() {
                Some(p) => out = Some(PathBuf::from(p)),
                None => return usage(),
            },
            "--in-place" => in_place = true,
            "--dry-run" => dry = true,
            s if s.starts_with('-') => return usage(),
            _ => pos.push(a),
        }
    }
    if pos.len() < 2
        || (out.is_some() && (in_place || pos.len() != 2))
        || (out.is_none() && !in_place && !dry)
    {
        return usage();
    }
    let edits = match std::fs::read_to_string(&pos[0])
        .map_err(|e| e.to_string())
        .and_then(|t| parse_csv(&t))
    {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}: {e}", pos[0]);
            return ExitCode::from(2);
        }
    };
    // Every board is edited before any is written, so a bad row leaves all of them as they were.
    let mut done = Vec::new();
    for path in &pos[1..] {
        let mut b = match kicad_pcb::read_board(path.as_ref()) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::from(2);
            }
        };
        match apply(&mut b, &edits) {
            Ok(mut a) => {
                a.file = path.clone();
                done.push((path.clone(), b, a));
            }
            Err(e) => {
                eprintln!("{path}: {e}; nothing was written");
                return ExitCode::from(1);
            }
        }
    }
    if !dry {
        // The edits are all or nothing; the writes are one file after another.
        for (path, b, a) in &done {
            // With --in-place an unchanged board is left alone; -o always writes, so the output is never stale.
            if a.changes() == 0 && out.is_none() {
                continue;
            }
            let to = out.clone().unwrap_or_else(|| PathBuf::from(path));
            if let Err(e) = kicad_pcb::write_board(b, &to) {
                eprintln!("{}: {e}", to.display());
                return ExitCode::from(2);
            }
            // The project carries the net classes and rules; write_board writes it only when it was edited.
            if out.is_some() && !b.project_edited() {
                let (from, dest) = (
                    PathBuf::from(path).with_extension("kicad_pro"),
                    to.with_extension("kicad_pro"),
                );
                if from.exists() && from != dest {
                    if let Err(e) = std::fs::copy(&from, &dest) {
                        eprintln!("{}: {e}", dest.display());
                        return ExitCode::from(2);
                    }
                }
            }
        }
    }
    let report: Vec<_> = done.iter().map(|(_, _, a)| a).collect();
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: kicad-batch <edits.csv> <board.kicad_pcb>... (-o <out.kicad_pcb> | --in-place | --dry-run)");
    ExitCode::from(2)
}
