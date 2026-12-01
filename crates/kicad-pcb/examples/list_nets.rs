//! List every net on a board with its net class and the pads it connects.
//!
//! `cargo run --example list_nets -- board.kicad_pcb`

use std::collections::BTreeMap;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: list_nets <board.kicad_pcb>")?;
    let board = kicad_pcb::read_board(Path::new(&path))?;

    let mut pads: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for fp in &board.footprints {
        for pad in &fp.pads {
            if let Some(net) = pad.net.as_deref() {
                pads.entry(net)
                    .or_default()
                    .push(format!("{}.{}", fp.reference, pad.number));
            }
        }
    }

    for (net, class) in &board.nets {
        let on = pads
            .get(net.as_str())
            .map(|p| p.join(" "))
            .unwrap_or_default();
        println!("{net:<20} {class:<10} {on}");
    }
    Ok(())
}
