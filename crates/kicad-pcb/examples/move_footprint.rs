//! Move one footprint and save the board. Every line that the move did not touch is written back
//! byte for byte, so a diff of the file shows only that footprint.
//!
//! `cargo run --example move_footprint -- board.kicad_pcb R1 2.5 -1 moved.kicad_pcb`

use std::path::Path;

fn mm(s: &str) -> Result<i64, Box<dyn std::error::Error>> {
    let v: f64 = s.parse()?;
    if !v.is_finite() || v.abs() > 10_000.0 {
        return Err(format!("{s} is not a distance in mm").into());
    }
    Ok((v * 1_000_000.0).round() as i64) // KiCad lengths are integer nanometres
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, reference, dx, dy, output] = args.as_slice() else {
        return Err(
            "usage: move_footprint <in.kicad_pcb> <ref> <dx mm> <dy mm> <out.kicad_pcb>".into(),
        );
    };

    let before = std::fs::read_to_string(input)?;
    let mut board = kicad_pcb::read_board(Path::new(input))?;
    let i = board.footprint_index(reference)?;
    let fp = &mut board.footprints[i];
    fp.position[0] += mm(dx)?;
    fp.position[1] += mm(dy)?;
    kicad_pcb::write_board(&board, Path::new(output))?;

    let after = std::fs::read_to_string(output)?;
    let (b, a) = (before.lines().count(), after.lines().count());
    let changed = before
        .lines()
        .zip(after.lines())
        .filter(|(x, y)| x != y)
        .count()
        + b.abs_diff(a);
    println!(
        "moved {reference} by ({dx}, {dy}) mm; {changed} of {} lines changed",
        before.lines().count()
    );
    Ok(())
}
