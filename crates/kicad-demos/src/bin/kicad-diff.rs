//! kicad-diff old.kicad_pcb new.kicad_pcb [-o diff.html]: what changed, as JSON on stdout, and optionally a page
//! with both boards drawn side by side and the changed parts boxed.
use kicad_demos::{diff::diff, svg::render};
use std::collections::BTreeSet;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 && !(args.len() == 4 && args[2] == "-o") {
        eprintln!("usage: kicad-diff <old.kicad_pcb> <new.kicad_pcb> [-o diff.html]");
        return ExitCode::from(2);
    }
    let read = |p: &str| {
        kicad_pcb::read_board(p.as_ref())
            .map(|b| kicad_pcb::dump(&b))
            .map_err(|e| format!("{p}: {e}"))
    };
    let (old, new) = match (read(&args[0]), read(&args[1])) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let c = diff(&old, &new);
    println!("{}", serde_json::to_string_pretty(&c).unwrap());
    if let Some(out) = args.get(3) {
        let mut hl: BTreeSet<String> = BTreeSet::new();
        hl.extend(c.parts_moved.iter().map(|x| x.0.clone()));
        hl.extend(c.parts_rotated.iter().map(|x| x.0.clone()));
        hl.extend(c.parts_flipped.iter().cloned());
        hl.extend(c.footprints_changed.iter().map(|x| x.0.clone()));
        hl.extend(c.values_changed.iter().map(|x| x.0.clone()));
        hl.extend(c.parts_added.iter().cloned());
        hl.extend(
            c.pads_reconnected
                .iter()
                .map(|x| x.0.split('.').next().unwrap_or("").to_string()),
        );
        let removed: BTreeSet<String> = c.parts_removed.iter().cloned().collect();
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>Board diff</title><style>body{{font:14px system-ui;margin:16px;background:#111;color:#eee}}div{{display:flex;gap:12px;flex-wrap:wrap}}figure{{flex:1 1 360px;margin:0}}svg{{width:100%;height:auto}}pre{{white-space:pre-wrap}}</style><div><figure><figcaption>{}</figcaption>{}</figure><figure><figcaption>{}</figcaption>{}</figure></div><pre>{}</pre>",
            args[0],
            render(&old, &removed.union(&hl).cloned().collect()),
            args[1],
            render(&new, &hl),
            serde_json::to_string_pretty(&c).unwrap().replace('<', "&lt;")
        );
        if let Err(e) = std::fs::write(out, page) {
            eprintln!("{out}: {e}");
            return ExitCode::from(2);
        }
    }
    if c.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
