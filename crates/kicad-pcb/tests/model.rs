//! The typed model.

mod common;

use kicad_pcb::dump::{FootprintAttr, PadKind, PadShape, ViaKind};
use kicad_pcb::sexpr::List;
use std::path::PathBuf;

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

#[test]
fn tiny_board_reads_into_the_model() {
    let b = kicad_pcb::read_board(&data("tiny.kicad_pcb")).unwrap();
    assert_eq!(b.version, Some(20241229));
    assert_eq!(b.thickness, 1_600_000);
    let names: Vec<_> = b.layers.iter().map(|l| (l.id, l.name.as_str())).collect();
    assert_eq!(
        &names[..4],
        &[(0, "F.Cu"), (1, "F.Mask"), (2, "B.Cu"), (3, "B.Mask")]
    );
    assert_eq!(b.nets.keys().collect::<Vec<_>>(), ["GND", "VCC"]);
    assert!(b.nets.values().all(|c| c == "Default"));

    assert_eq!(b.footprints.len(), 2);
    let r2 = &b.footprints[1];
    assert_eq!(
        (r2.reference.as_str(), r2.value.as_deref()),
        ("R2", Some("10k"))
    );
    assert_eq!(r2.lib_id, "Resistor_SMD:R_0603_1608Metric");
    assert_eq!(
        (r2.position, r2.rotation, r2.back),
        ([15_000_000, 5_000_000], 90.0, true)
    );
    assert_eq!(r2.attributes, [FootprintAttr::Smd]);
    let p = &r2.pads[0];
    assert_eq!(
        (p.number.as_str(), p.kind, p.shape),
        ("1", PadKind::Smd, PadShape::Rect)
    );
    assert_eq!(
        (p.local, p.rotation, p.size),
        ([825_000, 0], 90.0, [800_000, 950_000])
    );
    assert_eq!(p.layers, ["B.Cu", "B.Paste", "B.Mask"]);
    assert_eq!(p.net.as_deref(), Some("VCC"));

    assert_eq!(b.tracks.len(), 4);
    assert!(b
        .tracks
        .iter()
        .all(|t| t.net.as_deref() == Some("VCC") && t.width == 250_000));
    assert_eq!(b.tracks.iter().filter(|t| t.locked).count(), 1);
    assert_eq!(b.vias.len(), 1);
    let v = &b.vias[0];
    assert_eq!(
        (v.position, v.diameter, v.drill, v.kind),
        ([10_000_000, 2_000_000], 600_000, 300_000, ViaKind::Through)
    );
    assert_eq!(b.zones.len(), 1);
    let z = &b.zones[0];
    assert_eq!(
        (z.net.as_deref(), z.layers.as_slice(), z.clearance),
        (Some("GND"), &["B.Cu".to_string()][..], Some(500_000))
    );
    assert_eq!(z.outlines[0].len(), 4);
    assert_eq!(b.graphics.len(), 1);
    assert_eq!(b.graphics[0].layer, "Edge.Cuts");
}

#[test]
fn project_file_sets_rules_and_classes() {
    let text = std::fs::read_to_string(data("tiny.kicad_pcb")).unwrap();
    let pro = r#"{"board":{"design_settings":{"rules":{"min_clearance":0.15,"min_track_width":0.127,
        "min_via_diameter":0.45,"min_through_hole_diameter":0.2,"min_copper_edge_clearance":0.3}}},
        "net_settings":{"classes":[{"name":"Default","clearance":0.2,"track_width":0.25,"via_diameter":0.6,
        "via_drill":0.3},{"name":"Power","clearance":0.3,"track_width":0.5,"via_diameter":0.8,"via_drill":0.4}],
        "netclass_patterns":[{"netclass":"Power","pattern":"VC*"}]}}"#;
    let b = kicad_pcb::read_board_str(&text, "tiny.kicad_pcb", Some(pro)).unwrap();
    assert_eq!(b.rules.min_clearance, 150_000);
    assert_eq!(b.rules.min_track_width, 127_000);
    assert_eq!(b.rules.min_through_drill, 200_000);
    assert_eq!(
        b.net_classes
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["Default", "Power"]
    );
    // KiCad names the effective class: Power leaves fields (microvias, wire and bus widths) to Default.
    assert_eq!(b.nets["VCC"], "Power,Default");
    assert_eq!(b.nets["GND"], "Default");
}

/// Count the lists with this head among `l`'s children.
fn count(l: &List, heads: &[&str]) -> usize {
    l.lists()
        .filter(|c| c.head().is_some_and(|h| heads.contains(&h)))
        .count()
}

/// On the corpus: every board builds a model, and the model holds exactly as many footprints, pads,
/// tracks, arcs, vias and zones as the file.
#[test]
fn b2_model_counts_match_the_file() {
    let mut failures = Vec::new();
    let boards = common::boards();
    for p in &boards {
        let b = match kicad_pcb::read_board(p) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("{}: {e}", p.display()));
                continue;
            }
        };
        let root = b.doc.root().unwrap();
        let fps: Vec<&List> = root
            .lists()
            .filter(|c| matches!(c.head(), Some("footprint" | "module")))
            .collect();
        let pads: usize = fps.iter().map(|f| count(f, &["pad"])).sum();
        let want = [
            fps.len(),
            pads,
            count(root, &["segment"]),
            count(root, &["arc"]),
            count(root, &["via"]),
            count(root, &["zone"]),
        ];
        let got = [
            b.footprints.len(),
            b.footprints.iter().map(|f| f.pads.len()).sum(),
            b.tracks.len(),
            b.arcs.len(),
            b.vias.len(),
            b.zones.len(),
        ];
        if want != got {
            failures.push(format!("{}: file {want:?}, model {got:?}", p.display()));
        }
    }
    eprintln!("B2: {} boards, {} failures", boards.len(), failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A KiCad 10 file has no net table, so deleting the last item of a net removes the net, as a re-read of
/// the written file would; a file with a net table keeps it.
#[test]
fn deleting_a_nets_last_item_forgets_the_net_only_without_a_net_table() {
    let v10 = r#"(kicad_pcb (version 20250000) (generator "t")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal))
	(via (at 1 1) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "ONLY"))
	(via (at 2 2) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "KEPT"))
	(segment (start 2 2) (end 3 2) (width 0.2) (layer "F.Cu") (net "KEPT"))
)"#;
    let mut b = kicad_pcb::read_board_str(v10, "v10.kicad_pcb", None).unwrap();
    assert_eq!(b.nets.keys().collect::<Vec<_>>(), ["KEPT", "ONLY"]);
    b.remove_via(0);
    b.remove_via(0);
    assert_eq!(b.nets.keys().collect::<Vec<_>>(), ["KEPT"]);

    let tabled = std::fs::read_to_string(data("tiny.kicad_pcb")).unwrap();
    let mut b = kicad_pcb::read_board_str(&tabled, "tiny.kicad_pcb", None).unwrap();
    while !b.vias.is_empty() {
        b.remove_via(0);
    }
    while !b.tracks.is_empty() {
        b.remove_track(0);
    }
    assert_eq!(b.nets.keys().collect::<Vec<_>>(), ["GND", "VCC"]);
}

/// A drawing on copper keeps its net on the board after the net's last track is deleted (fuzz iteration 3075,
/// KiCad's drc_arc_arc_edge_clearance board).
#[test]
fn deleting_a_track_keeps_a_net_a_drawing_still_names() {
    let v10 = r#"(kicad_pcb (version 20250000) (generator "t")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal))
	(gr_arc (start 1 1) (mid 2 0) (end 3 1) (stroke (width 0.2) (type solid)) (layer "F.Cu") (net "DRAWN"))
	(segment (start 2 2) (end 3 2) (width 0.2) (layer "F.Cu") (net "DRAWN"))
)"#;
    let mut b = kicad_pcb::read_board_str(v10, "v10.kicad_pcb", None).unwrap();
    b.remove_track(0);
    assert_eq!(b.nets.keys().collect::<Vec<_>>(), ["DRAWN"]);
}

/// A deleted track or via leaves the groups and tuning patterns that list it, as KiCad does (fuzz iterations
/// 4776, 9682, 9739 on KiCad's QA boards).
#[test]
fn deleting_an_item_removes_it_from_groups_and_generated_members() {
    let v10 = r#"(kicad_pcb (version 20250000) (generator "t")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal))
	(segment (start 2 2) (end 3 2) (width 0.2) (layer "F.Cu") (net "N") (uuid "11111111-1111-1111-1111-111111111111"))
	(via (at 1 1) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "N") (uuid "22222222-2222-2222-2222-222222222222"))
	(group "" (uuid "33333333-3333-3333-3333-333333333333") (members "11111111-1111-1111-1111-111111111111" "22222222-2222-2222-2222-222222222222"))
	(generated (uuid "44444444-4444-4444-4444-444444444444") (type tuning_pattern) (members "11111111-1111-1111-1111-111111111111" "22222222-2222-2222-2222-222222222222"))
)"#;
    let mut b = kicad_pcb::read_board_str(v10, "v10.kicad_pcb", None).unwrap();
    b.remove_track(0);
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    assert!(!text.contains("11111111-1111"), "{text}");
    assert_eq!(
        text.matches("\"22222222-2222-2222-2222-222222222222\"")
            .count(),
        3,
        "{text}"
    );
    kicad_pcb::read_board_str(&text, "v10.kicad_pcb", None).unwrap();

    // Deleting every member drops the group and the tuning pattern too.
    let mut b = kicad_pcb::read_board_str(v10, "v10.kicad_pcb", None).unwrap();
    b.remove_track(0);
    b.remove_via(0);
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    assert!(
        !text.contains("(group") && !text.contains("(generated"),
        "{text}"
    );

    // A legacy timestamp is matched in its padded form.
    let v7 = r#"(kicad_pcb (version 20221018) (generator "t")
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(net 0 "")
	(net 1 "N")
	(segment (start 2 2) (end 3 2) (width 0.2) (layer "F.Cu") (net 1) (tstamp 5f3a1b2c))
	(segment (start 3 2) (end 4 2) (width 0.2) (layer "F.Cu") (net 1) (tstamp 5f3a1b2d))
	(group "" (id 33333333-3333-3333-3333-333333333333) (members 00000000-0000-0000-0000-00005f3a1b2c 00000000-0000-0000-0000-00005f3a1b2d))
)"#;
    let mut b = kicad_pcb::read_board_str(v7, "v7.kicad_pcb", None).unwrap();
    b.remove_track(0);
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    assert!(!text.contains("5f3a1b2c"), "{text}");
    assert!(text.contains("00005f3a1b2d"), "{text}");
}
