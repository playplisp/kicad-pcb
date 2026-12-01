# The canonical board dump (format 1)

`board-dump.schema.json` describes a board as JSON, written both by a script that runs inside KiCad (KiCad's own
code) and by the reader (`kicad_pcb::dump`), so the two can be compared. The Rust types in `crates/kicad-pcb/src/dump.rs` mirror it and
`crates/kicad-pcb/tests/schema.rs` keeps them in step. Change the schema, the types and the examples together.

## Units

- Lengths: integer nanometres (KiCad's internal unit), so most comparisons are exact.
- Angles: integer tenths of a degree, normalised to `0..3600`.
- Points: `[x, y]` in board coordinates (x right, y down, as KiCad stores them).
- Pad and zone outlines with curves: KiCad turns arcs into segments by its own error setting. The comparison
  checks curved outlines with a 1,000 nm tolerance; straight-edged ones exactly.

## Order (both writers must follow it, so a dump diff is meaningful)

| List | Sorted by |
|---|---|
| `board.layers` | `id` |
| `board.net_classes` | `name` ("Default" is a normal entry) |
| `nets` | `name` (net code 0, "no net", is left out) |
| `footprints` | `reference`, then `uuid` |
| `pads` | `number` as text, then `position` |
| `pad.layers`, `zone.layers` | layer id |
| `tracks` | `layer`, `net`, `start`, `end` (each segment written with `start` ≤ `end`) |
| `arcs` | `layer`, `net`, `start`, `mid`, `end` (as stored; not reversed) |
| `vias` | `position`, `net` |
| `zones` | `layers[0]`, `priority`, `net`, `uuid` |
| `graphics` | `layer`, `kind`, `points` |
| polygon `outer` | as KiCad stores it (no rotation of the start point) |
| object keys | as in the schema; maps (`polygons`, `filled`, `courtyard`) by key |

`uuid` fields are optional and excluded from equality in the round-trip tests (W1); they are compared in R1.

## Examples

`examples/tiny.json` is hand-written: two 0603 resistors (one on the back, rotated 270°), a track with a via,
and a GND zone.
