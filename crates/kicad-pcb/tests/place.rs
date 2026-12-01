//! Footprint rotate and flip (crate `place`). The KiCad check is `tests/kicad/check_place.py`: KiCad makes the
//! same edits on the original board, and KiCad's dumps of its file and ours must agree.

mod common;

use kicad_pcb::model::Board;
use std::path::{Path, PathBuf};

fn tiny() -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    kicad_pcb::read_board(&p).unwrap()
}

fn reread(b: &Board) -> Board {
    let text = kicad_pcb::writer::to_text(b).unwrap();
    kicad_pcb::read_board_str(&text, &b.file_name, None).unwrap()
}

#[test]
fn rotating_turns_pads_with_the_footprint() {
    let mut b = tiny();
    let before: Vec<_> = b.footprints[0]
        .pads
        .iter()
        .map(|p| kicad_pcb::geom::fp_to_board(&b.footprints[0], p.local))
        .collect();
    b.rotate_footprint(0, 90.0).unwrap();
    b.rotate_footprint(0, 270.0).unwrap();
    let b = reread(&b);
    let f = &b.footprints[0];
    assert_eq!(f.rotation, 0.0);
    let after: Vec<_> = f
        .pads
        .iter()
        .map(|p| kicad_pcb::geom::fp_to_board(f, p.local))
        .collect();
    assert_eq!(before, after);
    assert!(f.pads.iter().all(|p| p.rotation == 0.0));
}

#[test]
fn flipping_twice_gives_back_the_footprint() {
    let mut b = tiny();
    let original = kicad_pcb::writer::to_text(&b).unwrap();
    b.flip_footprint(0).unwrap();
    let f = &b.footprints[0];
    assert!(f.back);
    assert_eq!(f.rotation, 180.0);
    assert!(f
        .pads
        .iter()
        .all(|p| p.layers.iter().all(|l| !l.starts_with("F."))));
    b.flip_footprint(0).unwrap();
    // Same placement and layers; the texts' justify lists may differ in form only.
    let b = reread(&b);
    let o = kicad_pcb::read_board_str(&original, "t.kicad_pcb", None).unwrap();
    assert_eq!(b.footprints[0].pads, o.footprints[0].pads);
    assert_eq!(b.footprints[0].rotation, o.footprints[0].rotation);
    assert_eq!(b.footprints[0].back, o.footprints[0].back);
}

/// The Reference text's `(at ..)` line and whole list of footprint `R1`, as written.
fn ref_text(b: &Board) -> (String, String) {
    let text = kicad_pcb::writer::to_text(b).unwrap();
    let i = text.find("\"Reference\" \"R1\"").unwrap();
    let block = &text[i..i + text[i + 1..].find("(property").unwrap()];
    let line = |k: &str| {
        block
            .lines()
            .find(|l| l.trim_start().starts_with(k))
            .map(|l| l.trim().to_string())
            .unwrap_or_default()
    };
    (line("(at"), block.to_string())
}

/// KiCad 10 keeps a locked footprint text upright after rotate and flip (values from KiCad's own `Rotate` and
/// `Flip` on this board): a text that would read upside down turns half a turn and its justification swaps.
#[test]
fn texts_keep_upright_as_kicad_does() {
    let mut b = tiny();
    b.rotate_footprint(0, 120.0).unwrap();
    assert_eq!(ref_text(&b).0, "(at 0 -1.43 120)");
    b.rotate_footprint(0, 80.0).unwrap();
    assert_eq!(ref_text(&b).0, "(at 0 -1.43 20)");
    let mut b = tiny();
    b.rotate_footprint(0, 30.0).unwrap();
    b.flip_footprint(0).unwrap();
    // -30 reads upside down: 150.
    assert_eq!(ref_text(&b).0, "(at 0 1.43 150)");
    assert!(ref_text(&b).1.contains("mirror"));
}

/// Write edited copies for `tests/kicad/check_place.py`: per board, the first four footprints get rotate 30,
/// rotate 120, flip, and flip then rotate 45. Run with
/// `KICAD_PCB_PLACE_OUT=<dir> cargo test -p kicad-pcb --test place kicad_check_place -- --ignored`, then
/// `python3 tests/kicad/check_place.py <dir> <dir with dump_kicad.py>` where KiCad is.
#[test]
#[ignore]
fn kicad_check_place() {
    let out =
        PathBuf::from(std::env::var_os("KICAD_PCB_PLACE_OUT").expect("set KICAD_PCB_PLACE_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let ops: [&[(&str, f64)]; 4] = [
        &[("rotate", 30.0)],
        &[("rotate", 120.0)],
        &[("flip", 0.0)],
        &[("flip", 0.0), ("rotate", 45.0)],
    ];
    let tiny_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/flip_cases.kicad_pcb");
    let mut paths = vec![tiny_path, cases];
    paths.extend(
        common::boards()
            .into_iter()
            .filter(|p| common::kicad_dump(p).is_some()),
    );
    let mut manifest = Vec::new();
    for p in paths {
        let Ok(mut b) = kicad_pcb::read_board(&p) else {
            continue;
        };
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        let mut done = Vec::new();
        let mut failed = None;
        for (i, op) in ops.iter().enumerate().take(b.footprints.len()) {
            for (what, deg) in op.iter() {
                let r = match *what {
                    "rotate" => b.rotate_footprint(i, *deg),
                    _ => b.flip_footprint(i),
                };
                if let Err(e) = r {
                    failed = Some(e.to_string());
                }
            }
            done.push(serde_json::json!({"index": i, "ops": op.iter().map(|(w, d)| serde_json::json!([w, d])).collect::<Vec<_>>()}));
        }
        if let Some(e) = failed {
            eprintln!("{stem}: {e}");
            continue;
        }
        let orig = out.join(format!("{stem}.orig.kicad_pcb"));
        std::fs::copy(&p, &orig).unwrap();
        if let Ok(pro) = std::fs::read(p.with_extension("kicad_pro")) {
            std::fs::write(orig.with_extension("kicad_pro"), &pro).unwrap();
            std::fs::write(out.join(format!("{stem}.ours.kicad_pro")), &pro).unwrap();
        }
        kicad_pcb::write_board(&b, &out.join(format!("{stem}.ours.kicad_pcb"))).unwrap();
        manifest.push(serde_json::json!({"stem": stem, "footprints": done}));
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    eprintln!("{} boards in {}", manifest.len(), out.display());
}

/// The review cases, with KiCad 10's own results on `tests/data/flip_cases.kicad_pcb` (the KiCad check runs
/// the same board): a left-justified text at 0 degrees stays at 0 and left-justified when flipped, an arc's ends
/// swap, a text box's angle becomes 180 - a, and a trapezoid's delta mirrors.
#[test]
fn flip_matches_kicad_on_the_review_cases() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/flip_cases.kicad_pcb");
    let mut b = kicad_pcb::read_board(&p).unwrap();
    b.flip_footprint(0).unwrap();
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    let fp = &text[text.find("(footprint").unwrap()..text.find("\"R2\"").unwrap()];
    let after = |key: &str, n: usize| {
        let i = fp.find(key).unwrap();
        fp[i..]
            .split_whitespace()
            .take(n)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        after("(fp_text user \"J\"", 6),
        "(fp_text user \"J\" (at 1 -1)"
    );
    let j = fp.find("\"J\"").unwrap();
    assert!(fp[j..j + 200].contains("(justify left mirror)"));
    assert_eq!(after("(fp_arc", 4), "(fp_arc (start 1 1)");
    assert!(fp.contains("(end -1 1)"));
    let tb = fp.find("(fp_text_box").unwrap();
    assert!(fp[tb..tb + 200].contains("(angle 180)"));
    assert!(fp.contains("(rect_delta 0 -0.2)"));
}
