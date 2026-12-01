//! kicad-build: boards from a spec. The KiCad check is `tests/kicad/check_build.py`.

use kicad_demos::generate::{build, parse_spec, Built};
use std::path::{Path, PathBuf};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("specs/divider")
}

fn divider() -> (kicad_pcb::Board, Built) {
    let spec = parse_spec(&std::fs::read_to_string(dir().join("divider.json")).unwrap()).unwrap();
    build(&spec, &dir(), "divider.kicad_pcb").unwrap()
}

#[test]
fn the_example_parts_land_on_their_nets() {
    let (b, built) = divider();
    assert_eq!((built.parts, built.nets, built.pads_on_nets), (3, 3, 6));
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    let b = kicad_pcb::read_board_str(&text, "divider.kicad_pcb", None).unwrap();
    let pad = |r: &str, n: &str| {
        let f = b.footprints.iter().find(|f| f.reference == r).unwrap();
        let p = f.pads.iter().find(|p| p.number == n).unwrap();
        (kicad_pcb::geom::fp_to_board(f, p.local), p.net.clone())
    };
    assert_eq!(pad("J1", "1"), ([5_000_000, 8_730_000], Some("VIN".into())));
    assert_eq!(pad("J1", "2").1.as_deref(), Some("GND"));
    assert_eq!(
        pad("R1", "2"),
        ([15_950_000, 7_000_000], Some("OUT".into()))
    );
    let r2 = b.footprints.iter().find(|f| f.reference == "R2").unwrap();
    assert!(r2.back);
    assert_eq!(r2.rotation, 90.0);
    assert_eq!(r2.value.as_deref(), Some("4k7"));
    assert_eq!(pad("R2", "1").1.as_deref(), Some("OUT"));
    assert_eq!(pad("R2", "2").1.as_deref(), Some("GND"));
    let edge = b.graphics.iter().filter(|g| g.layer == "Edge.Cuts").count();
    assert_eq!(edge, 4);
}

#[test]
fn a_bad_spec_is_refused() {
    let text = std::fs::read_to_string(dir().join("divider.json")).unwrap();
    let bad = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        parse_spec(&text.replacen(from, to, 1))
            .and_then(|s| build(&s, &dir(), "x.kicad_pcb").map(|_| ()))
            .unwrap_err()
    };
    assert!(bad("\"R2.2\"", "\"R9.2\"").contains("no part R9"));
    assert!(bad("\"R2.2\"", "\"R1.1\"").contains("two nets"));
    assert!(bad("\"R2.2\"", "\"R2.7\"").contains("no pad"));
    assert!(bad("\"R2.2\"", "\"R2\"").contains("<ref>.<pad>"));
    assert!(bad("\"width_mm\": 30", "\"width_mm\": 0").contains("size"));
    assert!(bad("\"side\": \"back\"", "\"side\": \"under\"").contains("unknown variant"));
    assert!(bad("\"R_0805.kicad_mod\"", "\"missing.kicad_mod\"").contains("missing.kicad_mod"));
    // A net named twice is not silently merged or dropped.
    assert!(bad("\"OUT\":", "\"VIN\":").contains("net VIN is given twice"));
    // Sizes and positions a board cannot have.
    assert!(bad("\"width_mm\": 30", "\"width_mm\": 1e300").contains("size"));
    assert!(bad("\"x_mm\": 15", "\"x_mm\": 1e300").contains("position"));
    // References a net cannot name.
    assert!(bad("\"ref\": \"R1\"", "\"ref\": \"\"").contains("not a reference"));
    assert!(bad("\"ref\": \"R1\"", "\"ref\": \"R.1\"").contains("not a reference"));
    assert!(bad("\"ref\": \"R1\"", "\"ref\": \"R2\"").contains("twice"));
    // A pad listed twice in one net says so.
    assert!(bad("\"R1.1\"]", "\"R1.1\", \"R1.1\"]").contains("listed twice"));
}

#[test]
fn a_spec_edge_is_handled() {
    let text = std::fs::read_to_string(dir().join("divider.json")).unwrap();
    // A rotation many turns round is the same place; an empty net is not counted.
    let spec = parse_spec(&text.replacen("\"rot\": 90", "\"rot\": 1e17", 1).replacen(
        "\"nets\": {",
        "\"nets\": { \"SPARE\": [],",
        1,
    ))
    .unwrap();
    let (b, built) = build(&spec, &dir(), "x.kicad_pcb").unwrap();
    assert_eq!(built.nets, 3);
    let r2 = b.footprints.iter().find(|f| f.reference == "R2").unwrap();
    assert!((1e17f64.rem_euclid(360.0) - r2.rotation.rem_euclid(360.0)).abs() < 1e-6);
    // A board bigger than A4 gets a bigger sheet.
    let big = parse_spec(&text.replacen("\"width_mm\": 30", "\"width_mm\": 350", 1)).unwrap();
    let (b, _) = build(&big, &dir(), "x.kicad_pcb").unwrap();
    assert!(kicad_pcb::writer::to_text(&b)
        .unwrap()
        .contains("(paper \"A3\")"));
}

/// Writes the example and what KiCad must find in it, for `tests/kicad/check_build.py`:
/// `KICAD_BUILD_OUT=<dir> cargo test -p kicad-demos --test generate kicad_check_build -- --ignored`.
#[test]
#[ignore]
fn kicad_check_build() {
    let out = PathBuf::from(std::env::var_os("KICAD_BUILD_OUT").expect("set KICAD_BUILD_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let (b, built) = divider();
    kicad_pcb::write_board(&b, &out.join("divider.kicad_pcb")).unwrap();
    let parts: Vec<_> = b
        .footprints
        .iter()
        .map(|f| {
            let pads: Vec<_> = f
                .pads
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "number": p.number,
                        "at": kicad_pcb::geom::fp_to_board(f, p.local),
                        "net": p.net.clone().unwrap_or_default(),
                    })
                })
                .collect();
            serde_json::json!({
                "reference": f.reference,
                "back": f.back,
                "rotation": f.rotation,
                "value": f.value,
                "pads": pads,
            })
        })
        .collect();
    let want = serde_json::json!({
        "file": "divider.kicad_pcb",
        "outline_mm": [built.width_mm, built.height_mm],
        "footprints": parts,
    });
    std::fs::write(
        out.join("divider.json"),
        serde_json::to_string_pretty(&want).unwrap(),
    )
    .unwrap();
}
