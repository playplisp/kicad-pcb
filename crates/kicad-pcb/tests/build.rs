//! Boards from code (crate `build`): footprints from `.kicad_mod` text, pad nets, board graphics. The KiCad
//! check is `tests/kicad/check_build.py`: KiCad loads the result and its pads, nets and outline must match.

mod common;

use kicad_pcb::geom::fp_to_board;
use kicad_pcb::model::Board;
use kicad_pcb::{Placement, SwapReport};
use std::path::{Path, PathBuf};

fn tiny() -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    kicad_pcb::read_board(&p).unwrap()
}

fn reread(b: &Board) -> Board {
    let text = kicad_pcb::writer::to_text(b).unwrap();
    kicad_pcb::read_board_str(&text, &b.file_name, None).unwrap()
}

/// A library footprint as KiCad 9 writes one: two pads 1.6 mm apart, fields, a silkscreen line.
pub const MOD: &str = r#"(footprint "R_Test"
	(version 20241229)
	(generator "pcbnew")
	(generator_version "9.0")
	(layer "F.Cu")
	(property "Reference" "REF**"
		(at 0 -1.4 0)
		(layer "F.SilkS")
		(uuid "11111111-1111-1111-1111-111111111111")
		(effects (font (size 1 1) (thickness 0.15)))
	)
	(property "Value" "R_Test"
		(at 0 1.4 0)
		(layer "F.Fab")
		(uuid "22222222-2222-2222-2222-222222222222")
		(effects (font (size 1 1) (thickness 0.15)))
	)
	(attr smd)
	(fp_line
		(start -0.3 -0.7)
		(end 0.3 -0.7)
		(stroke (width 0.12) (type solid))
		(layer "F.SilkS")
		(uuid "33333333-3333-3333-3333-333333333333")
	)
	(pad "1" smd roundrect
		(at -0.8 0)
		(size 0.9 1)
		(layers "F.Cu" "F.Mask" "F.Paste")
		(roundrect_rratio 0.25)
		(uuid "44444444-4444-4444-4444-444444444444")
	)
	(pad "2" smd roundrect
		(at 0.8 0)
		(size 0.9 1)
		(layers "F.Cu" "F.Mask" "F.Paste")
		(roundrect_rratio 0.25)
		(uuid "55555555-5555-5555-5555-555555555555")
	)
)
"#;

/// The same footprint as KiCad 7 writes it: `fp_text` reference and value, `tstamp`s.
const LEGACY_MOD: &str = r#"(footprint "R_Test" (version 20221018) (generator pcbnew)
  (layer "F.Cu")
  (attr smd)
  (fp_text reference "REF**" (at 0 -1.4) (layer "F.SilkS")
      (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 11111111-1111-1111-1111-111111111111)
  )
  (fp_text value "R_Test" (at 0 1.4) (layer "F.Fab")
      (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 22222222-2222-2222-2222-222222222222)
  )
  (fp_line (start -0.3 -0.7) (end 0.3 -0.7)
    (stroke (width 0.12) (type solid)) (layer "F.SilkS") (tstamp 33333333-3333-3333-3333-333333333333))
  (pad "1" smd roundrect (at -0.8 0) (size 0.9 1) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)
    (tstamp 44444444-4444-4444-4444-444444444444))
  (pad "2" smd roundrect (at 0.8 0) (size 0.9 1) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)
    (tstamp 55555555-5555-5555-5555-555555555555))
)
"#;

const MM: i64 = 1_000_000;

#[test]
fn a_footprint_from_a_kicad_mod_lands_where_asked() {
    let mut b = tiny();
    let n = b.footprints.len();
    let at = Placement {
        position: [20 * MM, 10 * MM],
        rotation: 90.0,
        back: false,
    };
    let i = b
        .add_footprint(
            "Test:R_Test",
            MOD,
            "R9",
            at,
            &[("1", "GND"), ("2", "SENSE")],
        )
        .unwrap();
    let b = reread(&b);
    assert_eq!(b.footprints.len(), n + 1);
    let f = &b.footprints[i];
    assert_eq!(f.reference, "R9");
    assert_eq!(f.lib_id, "Test:R_Test");
    assert_eq!(f.position, [20 * MM, 10 * MM]);
    assert_eq!(f.rotation, 90.0);
    assert!(!f.back);
    // Pad 1 is 0.8 mm left of centre; turned 90 degrees counter-clockwise on screen it sits 0.8 mm below.
    let p1 = f.pads.iter().find(|p| p.number == "1").unwrap();
    assert_eq!(fp_to_board(f, p1.local), [20 * MM, 10 * MM + 800_000]);
    assert_eq!(p1.net.as_deref(), Some("GND"));
    let p2 = f.pads.iter().find(|p| p.number == "2").unwrap();
    assert_eq!(p2.net.as_deref(), Some("SENSE"));
    // The new net went into the net table, and no uuid from the library survives.
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    assert!(text.contains("(net 3 \"SENSE\")"));
    assert!(!text.contains("11111111-1111"));
}

#[test]
fn a_footprint_on_the_back_is_flipped() {
    let mut b = tiny();
    let at = Placement {
        position: [5 * MM, 5 * MM],
        rotation: 0.0,
        back: true,
    };
    let i = b.add_footprint("Test:R_Test", MOD, "R9", at, &[]).unwrap();
    let b = reread(&b);
    let f = &b.footprints[i];
    assert!(f.back);
    assert_eq!(f.rotation, 0.0);
    assert!(f
        .pads
        .iter()
        .all(|p| p.layers.iter().all(|l| l.starts_with("B."))));
    // KiCad's back side at rotation 0 is the front mirrored top to bottom: pad 1 stays on the left.
    let p1 = f.pads.iter().find(|p| p.number == "1").unwrap();
    assert_eq!(fp_to_board(f, p1.local), [5 * MM - 800_000, 5 * MM]);
}

#[test]
fn bad_requests_are_refused() {
    let mut b = tiny();
    let at = Placement {
        position: [0, 0],
        rotation: 0.0,
        back: false,
    };
    assert!(
        b.add_footprint("T:R", MOD, "R1", at, &[]).is_err(),
        "R1 is taken"
    );
    assert!(
        b.add_footprint("T:R", MOD, "R9", at, &[("3", "GND")])
            .is_err(),
        "no pad 3"
    );
    let newer = MOD.replace("20241229", "20991231");
    assert!(
        b.add_footprint("T:R", &newer, "R9", at, &[]).is_err(),
        "newer file"
    );
    assert!(b
        .add_board_line("Nope.Cuts", [0, 0], [MM, 0], 100_000)
        .is_err());
}

#[test]
fn an_outline_is_four_edge_cuts_lines() {
    let mut b = tiny();
    let before = b.graphics.iter().filter(|g| g.layer == "Edge.Cuts").count();
    b.add_outline_rect([0, 0], [30 * MM, 20 * MM], 50_000)
        .unwrap();
    b.add_board_arc("Edge.Cuts", [0, 0], [MM, MM], [2 * MM, 0], 50_000)
        .unwrap();
    let b = reread(&b);
    let edge: Vec<_> = b
        .graphics
        .iter()
        .filter(|g| g.layer == "Edge.Cuts")
        .collect();
    assert_eq!(edge.len(), before + 5);
    assert!(edge.iter().filter(|g| g.head == "gr_line").count() >= 4);
    assert!(edge.iter().all(|g| g.uuid.is_some()));
}

#[test]
fn pad_nets_can_change_later() {
    let mut b = tiny();
    b.set_pad_nets(0, &[("1", "VCC"), ("2", "NEW")]).unwrap();
    let b = reread(&b);
    let f = &b.footprints[0];
    let net = |n: &str| f.pads.iter().find(|p| p.number == n).unwrap().net.clone();
    assert_eq!(net("1").as_deref(), Some("VCC"));
    assert_eq!(net("2").as_deref(), Some("NEW"));
}

/// Write built boards for `tests/kicad/check_build.py`: per corpus board with a KiCad dump, footprint `MOD`
/// placed front (rotation 30) and back (rotation 120) with nets, plus an Edge.Cuts rectangle. KiCad 7 boards get
/// `LEGACY_MOD`, so the `tstamp` form is checked too.
/// `KICAD_PCB_BUILD_OUT=<dir> cargo test -p kicad-pcb --test build kicad_check_build -- --ignored`.
#[test]
#[ignore]
fn kicad_check_build() {
    let out =
        PathBuf::from(std::env::var_os("KICAD_PCB_BUILD_OUT").expect("set KICAD_PCB_BUILD_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let mut boards = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb")];
    boards.extend(
        common::boards()
            .into_iter()
            .filter(|p| common::kicad_dump(p).is_some()),
    );
    // KiCad 8's format, so boards from KiCad 8 on can take it.
    let kicad_mod = MOD.replace("(version 20241229)", "(version 20240108)");
    let mut manifest = vec![];
    for p in boards {
        let Ok(mut b) = kicad_pcb::read_board(&p) else {
            continue;
        };
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        let mut placed = vec![];
        // KiCad 7 boards take the KiCad 7 form; KiCad 8 and later the KiCad 8 form.
        let kicad_mod = if b.version.unwrap_or(0) < 20240108 {
            LEGACY_MOD
        } else {
            kicad_mod.as_str()
        };
        let mut ok = true;
        for (k, (rot, back)) in [(30.0, false), (120.0, true)].into_iter().enumerate() {
            let reference = format!("TESTB{k}");
            let at = Placement {
                position: [(10 + 5 * k as i64) * MM, 10 * MM],
                rotation: rot,
                back,
            };
            let nets = [("1", "KICAD_PCB_A"), ("2", "KICAD_PCB_B")];
            match b.add_footprint("Test:R_Test", kicad_mod, &reference, at, &nets) {
                Ok(i) => {
                    let f = &b.footprints[i];
                    let pads: Vec<_> = f
                        .pads
                        .iter()
                        .map(|q| serde_json::json!({"number": q.number, "at": fp_to_board(f, q.local), "net": q.net}))
                        .collect();
                    placed.push(serde_json::json!({"reference": reference, "back": back, "rotation": rot, "pads": pads}));
                }
                Err(_) => ok = false, // An older file than the test footprint.
            }
        }
        if !ok {
            continue;
        }
        // A board whose outline layer has another name is left out.
        if b.add_outline_rect([-100 * MM, -100 * MM], [-50 * MM, -70 * MM], 50_000)
            .is_err()
        {
            continue;
        }
        let file = format!("{stem}.kicad_pcb");
        kicad_pcb::write_board(&b, &out.join(&file)).unwrap();
        manifest.push(serde_json::json!({"file": file, "footprints": placed}));
    }
    let n = manifest.len();
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    eprintln!("{n} boards written");
}

#[test]
fn review_cases_for_new_footprints_and_drawings() {
    let at = Placement {
        position: [0, 0],
        rotation: 0.0,
        back: false,
    };
    // A group's members follow its items to their new uuids.
    let grouped = MOD.replacen(
        "\t(pad \"1\"",
        "\t(group \"g\"\n\t\t(uuid \"66666666-6666-6666-6666-666666666666\")\n\t\t(members \"33333333-3333-3333-3333-333333333333\")\n\t)\n\t(pad \"1\"",
        1,
    );
    let mut b = tiny();
    b.add_footprint("T:R", &grouped, "R9", at, &[]).unwrap();
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    let m = text.find("(members").unwrap();
    let member = text[m..].split('"').nth(1).unwrap().to_string();
    assert_ne!(member, "33333333-3333-3333-3333-333333333333");
    assert!(
        text.matches(member.as_str()).count() == 2,
        "the line has the member's uuid"
    );
    // No Reference to name it by; a rotation that is not a number.
    let nameless = MOD.replace(
        "(property \"Reference\" \"REF**\"",
        "(property \"Other\" \"REF**\"",
    );
    assert!(b.add_footprint("T:R", &nameless, "R10", at, &[]).is_err());
    let nan = Placement {
        rotation: f64::NAN,
        ..at
    };
    assert!(b.add_footprint("T:R", MOD, "R10", nan, &[]).is_err());
    let n = b.footprints.len();
    // A library pad's own net goes.
    let netted = MOD.replacen(
        "(roundrect_rratio 0.25)",
        "(roundrect_rratio 0.25)\n\t\t(net 7 \"LIB\")",
        1,
    );
    b.add_footprint("T:R", &netted, "R10", at, &[("2", "GND")])
        .unwrap();
    assert_eq!(b.footprints.len(), n + 1);
    assert!(!kicad_pcb::writer::to_text(&b).unwrap().contains("LIB"));
    // Drawings that are not drawings.
    assert!(b.add_board_line("Edge.Cuts", [0, 0], [MM, 0], 0).is_err());
    assert!(b
        .add_board_line("Edge.Cuts", [MM, MM], [MM, MM], 100_000)
        .is_err());
    assert!(b
        .add_board_arc("Edge.Cuts", [0, 0], [MM, 0], [2 * MM, 0], 100_000)
        .is_err());
    assert!(b.add_outline_rect([MM, 0], [0, MM], 100_000).is_err());
}

#[test]
fn an_older_board_gets_tstamps() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    let text = std::fs::read_to_string(p)
        .unwrap()
        .replace("(version 20241229)", "(version 20221018)");
    let mut b = kicad_pcb::read_board_str(&text, "old.kicad_pcb", None).unwrap();
    b.add_board_line("Edge.Cuts", [0, 0], [MM, 0], 100_000)
        .unwrap();
    let out = kicad_pcb::writer::to_text(&b).unwrap();
    let start = out.find("(gr_line (start 0 0) (end 1 0)").unwrap();
    let line = out[start..].lines().next().unwrap();
    assert!(line.contains("(tstamp "), "{line}");
}

/// MOD with a third pad, "3", 1.6 mm below pad 2.
fn mod_with_pad_3() -> String {
    MOD.replacen(
        "\t(pad \"2\"",
        "\t(pad \"3\" smd roundrect\n\t\t(at 0.8 1.6)\n\t\t(size 0.9 1)\n\t\t(layers \"F.Cu\" \"F.Mask\")\n\t\t(roundrect_rratio 0.25)\n\t)\n\t(pad \"2\"",
        1,
    )
}

#[test]
fn a_swap_keeps_place_and_nets_by_pad_number() {
    let mut b = tiny();
    let old = b.footprints[0].clone();
    let report = b
        .swap_footprint(0, "Test:R_Test3", &mod_with_pad_3())
        .unwrap();
    assert_eq!(
        report,
        SwapReport {
            dropped: vec![],
            unmatched: vec!["3".into()]
        }
    );
    let b = reread(&b);
    let i = b.footprint_index("R1").unwrap();
    let f = &b.footprints[i];
    assert_eq!(f.lib_id, "Test:R_Test3");
    assert_eq!(
        (f.position, f.rotation, f.back),
        (old.position, old.rotation, old.back)
    );
    assert_eq!(f.uuid, old.uuid);
    assert_eq!(f.value.as_deref(), Some("10k"), "the old Value stays");
    let net = |n: &str| f.pads.iter().find(|p| p.number == n).unwrap().net.clone();
    let old_net = |n: &str| old.pads.iter().find(|p| p.number == n).unwrap().net.clone();
    assert_eq!(net("1"), old_net("1"));
    assert_eq!(net("2"), old_net("2"));
    assert_eq!(net("3"), None);
    assert_eq!(f.pads.len(), 3);
}

#[test]
fn a_swap_on_the_back_stays_there_and_reports_lost_nets() {
    let mut b = tiny();
    let i = b.footprint_index("R2").unwrap();
    let old = b.footprints[i].clone();
    assert!(old.back);
    let one_pad = MOD.replacen("\t(pad \"2\"", "\t(fake \"2\"", 1);
    let report = b.swap_footprint(i, "Test:R_One", &one_pad).unwrap();
    let lost = old
        .pads
        .iter()
        .find(|p| p.number == "2")
        .unwrap()
        .net
        .clone()
        .unwrap();
    assert_eq!(report.dropped, vec![("2".to_string(), lost)]);
    let b = reread(&b);
    let f = &b.footprints[b.footprint_index("R2").unwrap()];
    assert!(f.back);
    assert_eq!((f.position, f.rotation), (old.position, old.rotation));
    assert!(f
        .pads
        .iter()
        .all(|p| p.layers.iter().all(|l| !l.starts_with("F."))));
}

/// Write swapped boards for `tests/kicad/check_build.py`: per corpus board with a KiCad dump, its first three
/// footprints swapped for `MOD` with a pad 3.
/// `KICAD_PCB_SWAP_OUT=<dir> cargo test -p kicad-pcb --test build kicad_check_swap -- --ignored`.
#[test]
#[ignore]
fn kicad_check_swap() {
    let out =
        PathBuf::from(std::env::var_os("KICAD_PCB_SWAP_OUT").expect("set KICAD_PCB_SWAP_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let mut boards = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb")];
    boards.extend(
        common::boards()
            .into_iter()
            .filter(|p| common::kicad_dump(p).is_some()),
    );
    let kicad_mod = mod_with_pad_3().replace("(version 20241229)", "(version 20240108)");
    let legacy = LEGACY_MOD.replacen(
        "  (pad \"2\"",
        "  (pad \"3\" smd roundrect (at 0.8 1.6) (size 0.9 1) (layers \"F.Cu\" \"F.Mask\") (roundrect_rratio 0.25))\n  (pad \"2\"",
        1,
    );
    let mut manifest = vec![];
    for p in boards {
        let Ok(mut b) = kicad_pcb::read_board(&p) else {
            continue;
        };
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        let mut swapped = vec![];
        let mut ok = true;
        for i in 0..b.footprints.len().min(3) {
            let reference = b.footprints[i].reference.clone();
            // Only footprints a reference finds: KiCad's check looks them up by it.
            if reference.is_empty()
                || b.footprints
                    .iter()
                    .filter(|f| f.reference == reference)
                    .count()
                    > 1
            {
                continue;
            }
            // As KiCad: the first old pad on copper with the number gives the net.
            let old_nets: Vec<_> = b.footprints[i]
                .pads
                .iter()
                .filter(|q| !q.number.is_empty() && q.layers.iter().any(|l| l.ends_with(".Cu")))
                .map(|q| (q.number.clone(), q.net.clone()))
                .collect();
            // KiCad 7 boards take the KiCad 7 form.
            let m = if b.version.unwrap_or(0) < 20240108 {
                &legacy
            } else {
                &kicad_mod
            };
            match b.swap_footprint(i, "Test:R_Test3", m) {
                Ok(_) => {
                    let f = &b.footprints[b.footprint_index(&reference).unwrap()];
                    let pads: Vec<_> = f
                        .pads
                        .iter()
                        .map(|q| {
                            let want = old_nets.iter().find(|(n, _)| *n == q.number).and_then(|(_, n)| n.clone());
                            assert_eq!(q.net, want, "{stem} {reference} pad {}", q.number);
                            serde_json::json!({"number": q.number, "at": fp_to_board(f, q.local), "net": q.net.clone().unwrap_or_default()})
                        })
                        .collect();
                    swapped.push(serde_json::json!({"reference": reference, "back": f.back, "rotation": f.rotation, "pads": pads}));
                }
                Err(e) => {
                    eprintln!("{stem}: {e}");
                    ok = false;
                }
            }
        }
        if !ok || swapped.is_empty() {
            continue;
        }
        let file = format!("{stem}.kicad_pcb");
        kicad_pcb::write_board(&b, &out.join(&file)).unwrap();
        manifest.push(serde_json::json!({"file": file, "footprints": swapped, "outline": false}));
    }
    let n = manifest.len();
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    eprintln!("{n} boards written");
}

/// The review cases for a swap, on tiny with R1 changed: a paste-only pad "2" before the copper one, a
/// numberless pad, a placed flag, DNP, a value that legacy overbar parsing would rewrite, and R2 renamed so
/// that two footprints share the reference "REF**".
#[test]
fn a_swap_follows_kicad_on_the_review_cases() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    let text = std::fs::read_to_string(p).unwrap();
    let text = text
        .replacen("\"R1\"", "\"REF**\"", 1)
        .replacen("\"R2\"", "\"REF**\"", 1)
        .replacen("\"10k\"", "\"~RESET~\"", 1)
        .replacen(
            "\t\t(attr smd)",
            "\t\t(attr smd dnp)\n\t\t(placed yes)\n\t\t(pad \"2\" smd rect\n\t\t\t(at 0 0)\n\t\t\t(size 0.5 0.5)\n\t\t\t(layers \"F.Paste\")\n\t\t\t(uuid \"00000000-0000-0000-0000-0000000000a1\")\n\t\t)",
            1,
        );
    let mut b = kicad_pcb::read_board_str(&text, "t.kicad_pcb", None).unwrap();
    let old = b.footprints[0].clone();
    let netted = old
        .pads
        .iter()
        .find(|p| p.number == "2" && p.net.is_some())
        .unwrap()
        .net
        .clone();
    // A numberless pad in the new footprint.
    let m = MOD.replacen(
        "\t(pad \"2\"",
        "\t(pad \"\" np_thru_hole circle\n\t\t(at 0 1)\n\t\t(size 1 1)\n\t\t(drill 1)\n\t\t(layers \"*.Cu\" \"*.Mask\")\n\t)\n\t(pad \"2\"",
        1,
    );
    let report = b.swap_footprint(0, "T:R", &m).unwrap();
    assert_eq!(report, SwapReport::default());
    let out = kicad_pcb::writer::to_text(&b).unwrap();
    let b = reread(&b);
    let f = &b.footprints[0];
    assert_eq!(f.reference, "REF**");
    let net = |n: &str| f.pads.iter().find(|p| p.number == n).unwrap().net.clone();
    assert_eq!(
        net("2"),
        netted,
        "the copper pad 2 gives its net, not the paste one"
    );
    assert_eq!(net(""), None);
    let fp = &out
        [out.find("(footprint").unwrap()..out.find("(footprint \"Resistor").unwrap_or(out.len())];
    assert!(fp.contains("~RESET~"));
    assert!(fp.contains("(placed yes)"));
    assert!(fp.contains("(attr smd dnp)"));
    assert!(
        fp.contains("(at 0 -1.43 0)") && !fp.contains("(at 0 -1.4 0)"),
        "the old Reference keeps its place"
    );
}
