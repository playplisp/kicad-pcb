//! A wasm32-unknown-unknown module that uses kicad-pcb the way a browser page does: no files, text in and out.
//! Build: `cargo build -p kicad-pcb --example wasm_smoke --target wasm32-unknown-unknown --release`; run
//! `node crates/kicad-pcb/tests/wasm/smoke.mjs <the .wasm> <a .kicad_pcb>`.
//!
//! Exports: `alloc(len) -> ptr` for the caller to copy the board text in; `smoke(ptr, len) -> ptr` reads the
//! board, dumps it, moves the first footprint 1 mm, adds a track (so the writer makes a new uuid) and writes the
//! board; the result is a JSON report at `ptr`, `result_len()` bytes long.

use std::cell::RefCell;

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// # Safety
/// `ptr` must come from `alloc(len)` and hold `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn smoke(ptr: *mut u8, len: usize) -> *const u8 {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    let report = run(&text).unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }));
    OUT.with(|o| {
        *o.borrow_mut() = report.to_string().into_bytes();
        o.borrow().as_ptr()
    })
}

fn run(text: &str) -> kicad_pcb::Result<serde_json::Value> {
    kicad_pcb::writer::seed_uuids(0x1234_5678);
    let mut b = kicad_pcb::read_board_str(text, "board.kicad_pcb", None)?;
    let dump = serde_json::to_string(&kicad_pcb::dump(&b)).unwrap_or_default();
    let unchanged = kicad_pcb::writer::to_text(&b)? == text;
    if let Some(f) = b.footprints.first_mut() {
        f.position[0] += 1_000_000;
    }
    let layer = b
        .layers
        .iter()
        .find(|l| l.name == "F.Cu")
        .map(|l| l.name.clone())
        .unwrap_or_default();
    b.tracks.push(kicad_pcb::model::Track {
        node: None,
        uuid: None,
        start: [0, 0],
        end: [1_000_000, 0],
        width: 200_000,
        layer,
        net: None,
        locked: false,
    });
    let written = kicad_pcb::writer::to_text(&b)?;
    let again = kicad_pcb::read_board_str(&written, "board.kicad_pcb", None)?;
    Ok(serde_json::json!({
        "footprints": b.footprints.len(),
        "dump_bytes": dump.len(),
        "unchanged_writes_same_bytes": unchanged,
        "tracks_after_write": again.tracks.len(),
        "tracks_before": b.tracks.len() - 1,
    }))
}
