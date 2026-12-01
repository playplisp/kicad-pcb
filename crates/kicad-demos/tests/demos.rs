use kicad_demos::{
    diff::diff,
    quote::{quote, FabLimits},
    svg::render,
};
use std::path::PathBuf;

fn tiny() -> kicad_pcb::Board {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/tiny.kicad_pcb");
    kicad_pcb::read_board(&p).unwrap()
}

#[test]
fn quote_tiny() {
    let q = quote(&kicad_pcb::dump(&tiny()), &FabLimits::default());
    assert!(q.copper_layers >= 2);
    assert!(q.parts >= 1);
    assert!(q.width_mm > 0.0 && q.height_mm > 0.0);
    println!("{}", serde_json::to_string_pretty(&q).unwrap());
}

#[test]
fn diff_sees_a_moved_part_and_written_file_round_trips() {
    let a = tiny();
    let mut b = a.clone();
    let r = b.footprints[0].reference.clone();
    b.footprints[0].position[0] += 2_000_000;
    let dir = std::env::temp_dir().join("kicad-demos-test");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("moved.kicad_pcb");
    kicad_pcb::write_board(&b, &out).unwrap();
    let back = kicad_pcb::read_board(&out).unwrap();
    let c = diff(&kicad_pcb::dump(&a), &kicad_pcb::dump(&back));
    assert_eq!(c.parts_moved, vec![(r, 2.0)]);
    assert!(c.nets_renamed.is_empty() && c.parts_added.is_empty());
    assert!(diff(&kicad_pcb::dump(&a), &kicad_pcb::dump(&a)).is_empty());
}

#[test]
fn svg_draws_the_board() {
    let s = render(&kicad_pcb::dump(&tiny()), &Default::default());
    assert!(s.starts_with("<svg") && s.contains("<path"));
}

#[test]
fn check_finds_a_duplicate_reference_and_a_part_off_the_board() {
    use kicad_demos::check::{check, Rules};
    let a = tiny();
    let clean = check(&kicad_pcb::dump(&a), &Rules::default());
    let mut b = a.clone();
    let r = b.footprints[0].reference.clone();
    let mut copy = b.footprints[0].clone();
    copy.uuid = None;
    copy.position = [10_000_000_000, 10_000_000_000];
    b.footprints.push(copy);
    let rep = check(&kicad_pcb::dump(&b), &Rules::default());
    let new: Vec<_> = rep
        .findings
        .iter()
        .filter(|f| !clean.findings.contains(f))
        .collect();
    assert!(
        new.iter()
            .any(|f| f.check == "references" && f.reference.as_deref() == Some(r.as_str())),
        "{new:?}"
    );
    assert!(new.iter().any(|f| f.check == "inside_outline"), "{new:?}");
    let off = Rules {
        references: false,
        inside_outline: false,
        ..Rules::default()
    };
    assert_eq!(
        check(&kicad_pcb::dump(&b), &off).findings.len(),
        check(&kicad_pcb::dump(&a), &off).findings.len()
    );
}

#[test]
fn batch_sets_a_field_on_matching_parts_and_writes_only_those_lines() {
    use kicad_demos::batch::{apply, parse_csv};
    let mut b = tiny();
    let r = b.footprints[0].reference.clone();
    let csv = format!("action,target,field,value\nset,{r},LCSC,C25744\nset,*,MPN,\"A, B\"\n");
    let edits = parse_csv(&csv).unwrap();
    let done = apply(&mut b, &edits).unwrap();
    assert!(done.changes() >= 2);
    let dir = std::env::temp_dir().join("kicad-demos-batch");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("batch.kicad_pcb");
    kicad_pcb::write_board(&b, &out).unwrap();
    let back = kicad_pcb::read_board(&out).unwrap();
    assert_eq!(
        back.property(&r, "LCSC").unwrap().as_deref(),
        Some("C25744")
    );
    assert_eq!(back.property(&r, "MPN").unwrap().as_deref(), Some("A, B"));
    // Running the list again changes nothing; a row that matches nothing is an error.
    let mut again = back.clone();
    assert_eq!(apply(&mut again, &edits).unwrap().changes(), 0);
    let bad = parse_csv("action,target,field,value\nset,NOPE*,LCSC,1\n").unwrap();
    assert!(apply(&mut again, &bad).unwrap_err().contains("row 2"));
}
