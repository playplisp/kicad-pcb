//! The schema, the Rust dump types and the examples agree.

use kicad_pcb::dump::BoardDump;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn schema() -> jsonschema::Validator {
    let text = std::fs::read_to_string(root().join("schema/board-dump.schema.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    jsonschema::validator_for(&value).expect("schema compiles")
}

fn examples() -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(root().join("schema/examples"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no examples in schema/examples");
    v
}

fn assert_valid(v: &jsonschema::Validator, value: &serde_json::Value, what: &str) {
    let errors: Vec<String> = v
        .iter_errors(value)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "{what} fails the schema:\n{}",
        errors.join("\n")
    );
}

#[test]
fn examples_match_schema() {
    let v = schema();
    for p in examples() {
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_valid(&v, &value, &p.display().to_string());
    }
}

#[test]
fn rust_types_round_trip_examples() {
    let v = schema();
    for p in examples() {
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let dump: BoardDump = serde_json::from_value(value.clone())
            .unwrap_or_else(|e| panic!("{}: Rust types reject it: {e}", p.display()));
        let back = serde_json::to_value(&dump).unwrap();
        assert_valid(&v, &back, "re-serialised example");
        assert_eq!(
            back,
            value,
            "{}: Rust types lose or add fields",
            p.display()
        );
    }
}

#[test]
fn schema_rejects_unknown_fields() {
    let v = schema();
    let p = &examples()[0];
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    value["surprise"] = serde_json::json!(1);
    assert!(!v.is_valid(&value));
}

#[test]
fn examples_follow_the_order_rules() {
    // schema/README.md "Order": the parts of it that a reader can get wrong without noticing.
    for p in examples() {
        let d: BoardDump = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let name = p.display().to_string();
        for t in &d.tracks {
            assert!(t.start <= t.end, "{name}: track written with start > end");
        }
        let keys: Vec<_> = d
            .tracks
            .iter()
            .map(|t| (&t.layer, &t.net, t.start, t.end))
            .collect();
        assert!(
            keys.windows(2).all(|w| w[0] <= w[1]),
            "{name}: tracks not sorted"
        );
        let refs: Vec<_> = d
            .footprints
            .iter()
            .map(|f| (&f.reference, &f.uuid))
            .collect();
        assert!(
            refs.windows(2).all(|w| w[0] <= w[1]),
            "{name}: footprints not sorted"
        );
        let nets: Vec<_> = d.nets.iter().map(|n| &n.name).collect();
        assert!(
            nets.windows(2).all(|w| w[0] < w[1]),
            "{name}: nets not sorted or repeated"
        );
        for f in &d.footprints {
            assert!(
                f.attributes.windows(2).all(|w| w[0] < w[1]),
                "{name}: {} attributes",
                f.reference
            );
            for pad in &f.pads {
                assert!(
                    (0..3600).contains(&pad.rotation),
                    "{name}: pad rotation out of range"
                );
            }
        }
    }
}
