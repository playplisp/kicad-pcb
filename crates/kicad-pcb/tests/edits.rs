//! Footprint properties, net renames and net class assignment (crate `edit`), on KiCad 5, 6, 9 and 10 files.
//! The KiCad check of the written files is `tests/kicad/check_edits.py` (run by `kicad_check_edits`).

mod common;

use kicad_pcb::model::Board;
use std::path::{Path, PathBuf};

fn tiny() -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    kicad_pcb::read_board(&p).unwrap()
}

fn reread(b: &Board) -> Board {
    let text = kicad_pcb::writer::to_text(b).unwrap();
    kicad_pcb::read_board_str(&text, &b.file_name, b.project_text()).unwrap()
}

#[test]
fn properties_read_set_add_and_remove() {
    let mut b = tiny();
    assert_eq!(b.property("R1", "Value").unwrap().as_deref(), Some("10k"));
    b.set_property("R1", "Value", "4k7").unwrap();
    b.set_property("R1", "LCSC", "C23162").unwrap();
    b.set_property("R2", "Reference", "R9").unwrap();
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    let b = reread(&b);
    assert_eq!(b.property("R1", "Value").unwrap().as_deref(), Some("4k7"));
    assert_eq!(b.property("R1", "LCSC").unwrap().as_deref(), Some("C23162"));
    assert!(b.footprint_index("R2").is_err());
    assert_eq!(
        b.footprints[b.footprint_index("R9").unwrap()].reference,
        "R9"
    );
    // The new field copies Value's layer, is hidden in the file's style, and has its own uuid.
    let start = text.find("\"LCSC\"").unwrap();
    let field = &text[start..start + text[start..].find("\n\t\t)").unwrap()];
    assert!(field.contains("(layer \"F.Fab\")"), "{field}");
    assert!(field.contains("(hide yes)"), "{field}");
    assert!(!field.contains("000000000012"), "{field}");
    // Removing it gives back the original file, apart from the other two edits.
    let mut b = b;
    assert!(b.remove_property("R1", "LCSC").unwrap());
    assert!(!b.remove_property("R1", "LCSC").unwrap());
    assert!(b.remove_property("R1", "Value").is_err());
    assert!(!kicad_pcb::writer::to_text(&b).unwrap().contains("LCSC"));
}

#[test]
fn tree_edits_keep_pending_model_edits() {
    let mut b = tiny();
    b.footprints[0].position[0] += 1_000_000;
    b.set_property("R1", "MPN", "RC0603FR-0710KL").unwrap();
    assert_eq!(b.footprints[0].position[0], 6_000_000);
    let b = reread(&b);
    assert_eq!(b.footprints[0].position[0], 6_000_000);
    assert_eq!(
        b.property("R1", "MPN").unwrap().as_deref(),
        Some("RC0603FR-0710KL")
    );
}

#[test]
fn a_net_is_renamed_everywhere() {
    let mut b = tiny();
    let pads_before = b
        .footprints
        .iter()
        .flat_map(|f| &f.pads)
        .filter(|p| p.net.as_deref() == Some("GND"))
        .count();
    let tracks_before = b
        .tracks
        .iter()
        .filter(|t| t.net.as_deref() == Some("GND"))
        .count();
    let zones_before = b
        .zones
        .iter()
        .filter(|z| z.net.as_deref() == Some("GND"))
        .count();
    b.rename_net("GND", "AGND").unwrap();
    assert!(b.rename_net("AGND", "VCC").is_err());
    assert!(b.rename_net("NOPE", "X").is_err());
    let b = reread(&b);
    assert!(!b.has_net("GND"));
    let n = |net: &str| {
        (
            b.footprints
                .iter()
                .flat_map(|f| &f.pads)
                .filter(|p| p.net.as_deref() == Some(net))
                .count(),
            b.tracks
                .iter()
                .filter(|t| t.net.as_deref() == Some(net))
                .count(),
            b.zones
                .iter()
                .filter(|z| z.net.as_deref() == Some(net))
                .count(),
        )
    };
    assert_eq!(n("AGND"), (pads_before, tracks_before, zones_before));
    assert_eq!(n("GND"), (0, 0, 0));
    assert!(pads_before > 0 && zones_before > 0);
}

/// A KiCad 10 board: nets by name, no net table.
const KICAD10: &str = r#"(kicad_pcb
	(version 20250926)
	(generator "pcbnew")
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
	)
	(footprint "R"
		(layer "F.Cu")
		(uuid "00000000-0000-0000-0000-000000000001")
		(at 5 5)
		(property "Reference" "R1"
			(at 0 -1.43 0)
			(layer "F.SilkS")
			(uuid "00000000-0000-0000-0000-000000000011")
			(effects (font (size 1 1) (thickness 0.15)))
		)
		(property "Value" "10k"
			(at 0 1.43 0)
			(layer "F.Fab")
			(uuid "00000000-0000-0000-0000-000000000012")
			(effects (font (size 1 1) (thickness 0.15)))
		)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "SDA") (uuid "00000000-0000-0000-0000-000000000013"))
	)
	(segment (start 5 5) (end 9 5) (width 0.2) (layer "F.Cu") (net "SDA") (uuid "00000000-0000-0000-0000-000000000021"))
)
"#;

const PRO: &str = r#"{
  "net_settings": {
    "classes": [
      {"name": "Default", "clearance": 0.2, "track_width": 0.2, "via_diameter": 0.6, "via_drill": 0.3, "priority": 2147483647},
      {"name": "I2C", "clearance": 0.15, "track_width": 0.15, "priority": 0}
    ],
    "meta": {"version": 4},
    "netclass_assignments": null,
    "netclass_patterns": []
  }
}
"#;

#[test]
fn kicad_10_nets_rename_and_take_a_class_from_the_project() {
    let mut b = kicad_pcb::read_board_str(KICAD10, "t.kicad_pcb", Some(PRO)).unwrap();
    assert_eq!(b.nets["SDA"], "Default");
    b.set_net_class("SDA", "I2C").unwrap();
    assert!(b.set_net_class("SDA", "Nope").is_err());
    // I2C leaves the via fields to Default, so KiCad's effective class is "I2C,Default".
    assert_eq!(b.nets["SDA"], "I2C,Default");
    b.rename_net("SDA", "I2C_SDA").unwrap();
    assert!(b.project_edited());
    let pro: serde_json::Value = serde_json::from_str(b.project_text().unwrap()).unwrap();
    assert_eq!(
        pro["net_settings"]["netclass_assignments"]["I2C_SDA"],
        serde_json::json!(["I2C"])
    );
    let b = reread(&b);
    assert_eq!(b.nets["I2C_SDA"], "I2C,Default");
    assert_eq!(b.tracks[0].net.as_deref(), Some("I2C_SDA"));
    assert_eq!(b.footprints[0].pads[0].net.as_deref(), Some("I2C_SDA"));
    // A board with no project cannot take a class (KiCad keeps them in the project).
    let mut b = kicad_pcb::read_board_str(KICAD10, "t.kicad_pcb", None).unwrap();
    assert!(b.set_net_class("SDA", "Default").is_err());
}

/// A KiCad 6 board: fp_text for Reference and Value, a plain `(property k v)` for the rest, net classes in the
/// board file as KiCad 5 had them.
const KICAD6: &str = r#"(kicad_pcb (version 20211014) (generator pcbnew)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "/~{RESET}")
  (net_class "Default" "This is the default net class."
    (clearance 0.2)
    (trace_width 0.25)
    (via_dia 0.8)
    (via_drill 0.4)
    (add_net "/~{RESET}")
  )
  (net_class "Power" ""
    (clearance 0.3)
    (trace_width 0.5)
    (via_dia 0.8)
    (via_drill 0.4)
  )
  (footprint "R" (layer "F.Cu")
    (tedit 5F68FEEE) (tstamp 00000000-0000-0000-0000-000000000001)
    (at 5 5)
    (property "Sheetfile" "t.kicad_sch")
    (attr smd)
    (fp_text reference "R1" (at 0 -1.43) (layer "F.SilkS")
      (effects (font (size 1 1) (thickness 0.15)))
      (tstamp 00000000-0000-0000-0000-000000000011)
    )
    (fp_text value "10k" (at 0 1.43) (layer "F.Fab")
      (effects (font (size 1 1) (thickness 0.15)))
      (tstamp 00000000-0000-0000-0000-000000000012)
    )
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "/~{RESET}") (tstamp 00000000-0000-0000-0000-000000000013))
  )
  (segment (start 5 5) (end 9 5) (width 0.25) (layer "F.Cu") (net 1) (tstamp 00000000-0000-0000-0000-000000000021))
)
"#;

#[test]
fn kicad_6_fp_text_properties_and_board_net_classes() {
    let mut b = kicad_pcb::read_board_str(KICAD6, "t.kicad_pcb", None).unwrap();
    assert_eq!(b.property("R1", "Value").unwrap().as_deref(), Some("10k"));
    b.set_property("R1", "Value", "22k").unwrap();
    b.set_property("R1", "LCSC", "C21190").unwrap();
    b.set_net_class("/~{RESET}", "Power").unwrap();
    b.rename_net("/~{RESET}", "/~{RST}").unwrap();
    let text = kicad_pcb::writer::to_text(&b).unwrap();
    assert!(text.contains("(property \"LCSC\" \"C21190\")"), "{text}");
    assert!(text.contains("(fp_text value \"22k\""), "{text}");
    let b = reread(&b);
    assert_eq!(b.property("R1", "LCSC").unwrap().as_deref(), Some("C21190"));
    assert_eq!(b.nets["/~{RST}"], "Power");
    assert_eq!(b.tracks[0].net.as_deref(), Some("/~{RST}"));
}

/// The KiCad check: write edited copies of the corpus boards (and the inline boards above) with a manifest of
/// what each must hold, for `tests/kicad/check_edits.py` to load in KiCad's Python. Run with
/// `KICAD_PCB_EDIT_OUT=<dir> cargo test -p kicad-pcb --test edits kicad_check_edits -- --ignored`, then
/// `python3 tests/kicad/check_edits.py <dir>` where KiCad is.
#[test]
#[ignore]
fn kicad_check_edits() {
    let out =
        PathBuf::from(std::env::var_os("KICAD_PCB_EDIT_OUT").expect("set KICAD_PCB_EDIT_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let mut manifest = Vec::new();
    let mut boards: Vec<(String, Board)> = vec![
        (
            "kicad10".into(),
            kicad_pcb::read_board_str(KICAD10, "kicad10.kicad_pcb", Some(PRO)).unwrap(),
        ),
        (
            "kicad6".into(),
            kicad_pcb::read_board_str(KICAD6, "kicad6.kicad_pcb", None).unwrap(),
        ),
        ("tiny".into(), tiny()),
    ];
    // Only boards KiCad 10 loads (it dumped them): the corpus also holds newer and broken QA files.
    for p in common::boards()
        .into_iter()
        .filter(|p| common::kicad_dump(p).is_some())
    {
        if let Ok(b) = kicad_pcb::read_board(&p) {
            let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
            boards.push((stem, b));
        }
    }
    for (stem, mut b) in boards {
        // The first footprint with a plain reference, and the net on most pads.
        let Some(r) = b
            .footprints
            .iter()
            .map(|f| f.reference.clone())
            .find(|r| !r.is_empty() && b.footprint_index(r).is_ok())
        else {
            continue;
        };
        let mut count = std::collections::BTreeMap::<String, usize>::new();
        for p in b.footprints.iter().flat_map(|f| &f.pads) {
            if let Some(n) = &p.net {
                *count.entry(n.clone()).or_default() += 1;
            }
        }
        let net = count.into_iter().max_by_key(|(_, c)| *c).map(|(n, _)| n);
        let edits = (|| -> kicad_pcb::Result<serde_json::Value> {
            b.set_property(&r, "Value", "test-value")?;
            b.set_property(&r, "LCSC", "C12345")?;
            let mut j =
                serde_json::json!({"reference": r, "value": "test-value", "lcsc": "C12345"});
            if let Some(net) = &net {
                let new = format!("{net}_test");
                b.rename_net(net, &new)?;
                j["net"] = serde_json::json!(new);
                j["pads"] = serde_json::json!(b
                    .footprints
                    .iter()
                    .flat_map(|f| &f.pads)
                    .filter(|p| p.net.as_deref() == Some(new.as_str()))
                    .count());
                let other = b
                    .net_classes
                    .iter()
                    .map(|c| c.name.clone())
                    .find(|c| c != "Default");
                if let Some(c) = other {
                    if b.set_net_class(&new, &c).is_ok() {
                        j["class"] = serde_json::json!(c);
                    }
                }
            }
            // The first board text and the first footprint text that have a uuid.
            let mut texts = Vec::new();
            for board_text in [true, false] {
                let all = b.texts();
                let unique = |u: &Option<String>| {
                    u.is_some() && all.iter().filter(|x| &x.uuid == u).count() == 1
                };
                let t = all
                    .iter()
                    .find(|t| {
                        unique(&t.uuid)
                            && t.footprint.is_none() == board_text
                            && t.kind != "fp_text value"
                    })
                    .cloned();
                if let Some(t) = t {
                    let new = format!("test {}\nline 2", t.kind);
                    b.set_text(t.uuid.as_deref().unwrap(), &new)?;
                    texts.push(serde_json::json!({"uuid": t.uuid, "text": new}));
                }
            }
            j["texts"] = serde_json::json!(texts);
            Ok(j)
        })();
        let mut j = match edits {
            Ok(j) => j,
            Err(e) => panic!("{stem}: {e}"),
        };
        let file = out.join(format!("{stem}.kicad_pcb"));
        kicad_pcb::write_board(&b, &file).unwrap();
        if b.project_text().is_some() && !b.project_edited() {
            std::fs::write(file.with_extension("kicad_pro"), b.project_text().unwrap()).unwrap();
        }
        j["file"] = serde_json::json!(file.file_name().unwrap().to_string_lossy());
        manifest.push(j);
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    eprintln!("{} edited boards in {}", manifest.len(), out.display());
}

#[test]
fn a_new_reference_must_stay_unique() {
    let mut b = tiny();
    assert!(b.set_property("R1", "Reference", "R2").is_err());
    assert!(b
        .set_properties(&[("R1", "Reference", "R5"), ("R2", "Reference", "R5")])
        .is_err());
    // A swap leaves both unique.
    b.set_properties(&[("R1", "Reference", "R2"), ("R2", "Reference", "R1")])
        .unwrap();
    assert_eq!(b.footprints[0].reference, "R2");
}

#[test]
fn renames_keep_project_patterns_and_assignments_right() {
    let pro = |assign: &str, pats: &str| {
        PRO.replace(
            "\"netclass_assignments\": null",
            &format!("\"netclass_assignments\": {assign}"),
        )
        .replace(
            "\"netclass_patterns\": []",
            &format!("\"netclass_patterns\": {pats}"),
        )
    };
    // An exact pattern follows the net.
    let p = pro("null", r#"[{"netclass": "I2C", "pattern": "SDA"}]"#);
    let mut b = kicad_pcb::read_board_str(KICAD10, "t.kicad_pcb", Some(&p)).unwrap();
    assert_eq!(b.nets["SDA"], "I2C,Default");
    b.rename_net("SDA", "SDA0").unwrap();
    assert_eq!(b.nets["SDA0"], "I2C,Default");
    // A wildcard that would stop matching is refused; one that still matches is fine.
    let p = pro("null", r#"[{"netclass": "I2C", "pattern": "SD*"}]"#);
    let mut b = kicad_pcb::read_board_str(KICAD10, "t.kicad_pcb", Some(&p)).unwrap();
    assert!(b.rename_net("SDA", "DATA").is_err());
    b.rename_net("SDA", "SDA1").unwrap();
    assert_eq!(b.nets["SDA1"], "I2C,Default");
    // A stale assignment for the new name does not put the renamed net in its class.
    let p = pro(r#"{"X": ["I2C"]}"#, "[]");
    let mut b = kicad_pcb::read_board_str(KICAD10, "t.kicad_pcb", Some(&p)).unwrap();
    b.rename_net("SDA", "X").unwrap();
    assert_eq!(b.nets["X"], "Default");
}

#[test]
fn kicad_6_projects_list_nets_in_their_classes() {
    let board = KICAD10.replace("(version 20250926)", "(version 20211014)");
    // A KiCad 6 project whose classes list no nets yet, with a stray assignment.
    let p = PRO
        .replace(
            "\"netclass_assignments\": null",
            r#""netclass_assignments": {"SDA": "Default"}"#,
        )
        .replace(r#""meta": {"version": 4}"#, r#""meta": {"version": 2}"#);
    let mut b = kicad_pcb::read_board_str(&board, "t.kicad_pcb", Some(&p)).unwrap();
    b.set_net_class("SDA", "I2C").unwrap();
    let v: serde_json::Value = serde_json::from_str(b.project_text().unwrap()).unwrap();
    let classes = v["net_settings"]["classes"].as_array().unwrap();
    assert_eq!(classes[1]["nets"], serde_json::json!(["SDA"]));
    assert!(classes[0].get("nets").is_none());
    assert!(v["net_settings"]["netclass_assignments"]
        .get("SDA")
        .is_none());
}

#[test]
fn board_and_footprint_texts_are_edited_by_uuid_or_content() {
    let text = KICAD10.replace(
        "\t(segment",
        "\t(gr_text \"REV A\"\n\t\t(at 10 10 0)\n\t\t(layer \"F.SilkS\")\n\t\t(uuid \"00000000-0000-0000-0000-000000000031\")\n\t\t(effects (font (size 1 1) (thickness 0.15)))\n\t)\n\t(gr_text locked \"REV A\" (at 10 20 0) (layer \"B.SilkS\") (uuid \"00000000-0000-0000-0000-000000000032\") (effects (font (size 1 1) (thickness 0.15))))\n\t(segment",
    );
    let mut b = kicad_pcb::read_board_str(&text, "t.kicad_pcb", None).unwrap();
    let t = b.texts();
    assert_eq!(t.len(), 2);
    assert_eq!(
        (t[1].text.as_str(), t[1].layer.as_str()),
        ("REV A", "B.SilkS")
    );
    b.set_text("00000000-0000-0000-0000-000000000031", "REV B\nline 2")
        .unwrap();
    assert!(b.set_text("nope", "x").is_err());
    assert_eq!(b.replace_text("REV A", "REV C").unwrap(), 1);
    let written = kicad_pcb::writer::to_text(&b).unwrap();
    assert!(written.contains("(gr_text \"REV B\\nline 2\""), "{written}");
    assert!(written.contains("(gr_text locked \"REV C\""), "{written}");
    let b = reread(&b);
    let shown: Vec<_> = b.graphics.iter().filter_map(|g| g.text.clone()).collect();
    assert_eq!(shown, ["REV B\nline 2", "REV C"]);

    // KiCad 6: fp_text user and value are texts; the reference is the Reference field and is left out.
    let fp6 = KICAD6.replace(
        "    (pad \"1\"",
        "    (fp_text user \"%R\" (at 0 0) (layer \"F.Fab\")\n      (effects (font (size 1 1) (thickness 0.15)))\n      (tstamp 00000000-0000-0000-0000-000000000014)\n    )\n    (pad \"1\"",
    );
    let mut b = kicad_pcb::read_board_str(&fp6, "t.kicad_pcb", None).unwrap();
    let t = b.texts();
    assert_eq!(
        t.iter()
            .map(|x| (x.kind.as_str(), x.text.as_str()))
            .collect::<Vec<_>>(),
        [("fp_text value", "10k"), ("fp_text user", "${REFERENCE}")]
    );
    assert_eq!(t[1].footprint.as_deref(), Some("R1"));
    assert_eq!(b.replace_text("${REFERENCE}", "${VALUE}").unwrap(), 1);
    assert!(kicad_pcb::writer::to_text(&b)
        .unwrap()
        .contains("(fp_text user \"${VALUE}\""));
}
