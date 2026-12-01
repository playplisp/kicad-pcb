//! kicad-check [--rules rules.json] [--github] board.kicad_pcb...: a CI check for hardware repos, with no KiCad.
//! Prints a JSON report per board (or GitHub annotations with `--github`) and exits 1 if any check fails
//! (2 if a board could not be read).
use kicad_demos::check::{check, github_annotations, Rules};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut rules = Rules::default();
    let (mut github, mut boards) = (false, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--github" => github = true,
            "--rules" => {
                let Some(p) = args.next() else {
                    return usage();
                };
                let parsed = std::fs::read_to_string(&p)
                    .map_err(|e| e.to_string())
                    .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()));
                match parsed {
                    Ok(r) => rules = r,
                    Err(e) => {
                        eprintln!("{p}: {e}");
                        return ExitCode::from(2);
                    }
                }
            }
            s if s.starts_with('-') => return usage(),
            _ => boards.push(a),
        }
    }
    if boards.is_empty() {
        return usage();
    }
    let (mut failed, mut unreadable) = (false, false);
    let mut reports = Vec::new();
    for path in &boards {
        let board = match kicad_pcb::read_board(path.as_ref()) {
            Ok(b) => b,
            Err(e) => {
                // Report it and go on, so one bad file does not hide the other boards' findings.
                eprintln!("{path}: {e}");
                unreadable = true;
                continue;
            }
        };
        let r = check(&kicad_pcb::dump(&board), &rules);
        failed |= !r.findings.is_empty();
        if github {
            print!("{}", github_annotations(path, &r));
            println!(
                "{path}: {} parts checked, {} findings",
                r.parts_checked,
                r.findings.len()
            );
        } else {
            reports.push(r);
        }
    }
    if !github {
        println!("{}", serde_json::to_string_pretty(&reports).unwrap());
    }
    if unreadable {
        ExitCode::from(2)
    } else if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: kicad-check [--rules rules.json] [--github] <board.kicad_pcb>...");
    ExitCode::from(2)
}
