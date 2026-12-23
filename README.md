# kicad-pcb

A Rust library that reads, edits and writes KiCad board files (`.kicad_pcb`) without KiCad installed.
It reads boards from KiCad 6 through 10, and older files on a best-effort basis.

When it writes a board, every line you didn't change comes back byte for byte, so a diff of the file shows
only your edit. Everything is checked against KiCad 10 itself. The reader's JSON dump of each test board
is compared with KiCad's own dump of the same board, across about 1,650 real boards from open hardware
projects and KiCad's test suite. Ten thousand random edits were each written, then loaded and re-saved by
KiCad, to make sure KiCad reads them back exactly as written.

```toml
[dependencies]
kicad-pcb = "0.1"
```

```rust
use std::path::Path;

let mut board = kicad_pcb::read_board(Path::new("board.kicad_pcb"))?;
board.set_property("R1", "LCSC", "C17414")?;
board.rename_net("Net-(U1-PA9)", "USB_TX")?;
let i = board.footprint_index("U1")?;
board.rotate_footprint(i, 90.0)?;
kicad_pcb::write_board(&board, Path::new("board.kicad_pcb"))?;
```

## Examples

Two short programs in `crates/kicad-pcb/examples` show the library at work.

List every net, its net class and the pads it connects:

```
$ cargo run --example list_nets -- board.kicad_pcb
GND                  Default    R1.2 R2.2
VCC                  Default    R1.1 R2.1
```

Move one part and save the board. On this board only the part's position line changes (keepout zones inside a
footprint move with it):

```
$ cargo run --example move_footprint -- board.kicad_pcb R1 2.5 -1 moved.kicad_pcb
moved R1 by (2.5, -1) mm; 1 of 298 lines changed
$ diff board.kicad_pcb moved.kicad_pcb
93c93
< 		(at 5 5)
---
> 		(at 7.5 4)
```

## What it can do

- **Read** a board and its `.kicad_pro` into a typed model: footprints, pads, tracks, arcs, vias, zones,
  drawings, nets, net classes and design rules. Lengths are integer nanometres, as in KiCad.
- **Dump** the board as JSON in a documented schema (`schema/board-dump.schema.json`), with pad shapes as
  polygons and the board outline chained.
- **Edit** parts and nets: set or remove fields, change text, rename nets, put nets in net classes, move,
  rotate and flip footprints, add and delete tracks and vias.
- **Build** boards from code: place footprints from `.kicad_mod` files, connect their pads, draw the outline
  and other board lines, and swap a part's footprint the way KiCad's Change Footprint does.
- **Write** the board back, touching only what changed.

It also builds for WebAssembly, so it runs in a browser with the board never leaving the user's machine.

## The demo tools

`crates/kicad-demos` has five small command-line tools built on the library. Each release has them prebuilt (see "Try it on your board" above), or install them with
`cargo install --git https://github.com/playplisp/kicad-pcb kicad-demos`.

| Tool | What it does | Exits with 1 when |
|---|---|---|
| `kicad-quote board.kicad_pcb` | Prints the size, layers, part and hole counts, smallest track, drill and via, and checks them against fab limits. | a check fails |
| `kicad-check [--rules rules.json] [--github] board.kicad_pcb...` | A CI check for hardware repos: fab limits, a board outline, every part with a unique reference and a value, every part inside the outline, and no overlapping courtyards. `--github` shows the problems on the pull request. | a check fails |
| `kicad-batch edits.csv board.kicad_pcb... (-o out \| --in-place \| --dry-run)` | Applies a spreadsheet of edits: fields such as LCSC numbers, MPNs and values on parts chosen by reference, pattern or field (`Value=100nF & Footprint=*0402*`), net renames and net classes. A row that matches nothing stops the run before anything is written. | a row fails |
| `kicad-diff old.kicad_pcb new.kicad_pcb [-o diff.html]` | Lists parts added, removed, moved, rotated or flipped, value and footprint changes, nets added, removed or renamed, and pads reconnected. `-o` draws both boards side by side. | the boards differ |
| `kicad-build spec.json -o board.kicad_pcb` | Makes a board from a short JSON spec: the outline, the parts (each a `.kicad_mod` file with a reference, position, rotation and side) and the nets. KiCad opens it with every part placed and every pad on its net. | the spec is wrong |

## Try it on your board

You need no KiCad and no Rust. Download the tools (Linux, macOS or Windows with Git Bash), then check a board:

```
curl -fsSL https://raw.githubusercontent.com/playplisp/kicad-pcb/main/scripts/install.sh | bash
export PATH="$HOME/.kicad-pcb/bin:$PATH"
kicad-check --github path/to/your-board.kicad_pcb
```

The script puts all five tools in `~/.kicad-pcb/bin` and checks the download against the release's `SHA256SUMS`.
The check exits with 1 when it finds a problem. A worked example with a good
board and a broken one, and their exact output, is in [`examples/divider`](examples/divider).

## Check every pull request

Add this file to your hardware repo as `.github/workflows/kicad-check.yml`. The action downloads the prebuilt tools,
so a run takes seconds:

```yaml
on: pull_request
jobs:
  kicad-check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: playplisp/kicad-pcb@main
        with:
          files: |
            hw/*.kicad_pcb
          # rules: hw/rules.json   # optional
```

Problems show on the pull request as errors on the board file. Use `version:` to pin the tools to a release (such as `version: v0.1.1`);
the default is the latest one. If you would rather build the tool yourself:
`cargo install --git https://github.com/playplisp/kicad-pcb kicad-demos --bin kicad-check`.

A rules file only sets what differs from the defaults:

```json
{ "min_track_mm": 0.09, "courtyards": false, "ignore": ["H1", "H2"] }
```

An edit list for `kicad-batch`, as any spreadsheet exports it:

```csv
action,target,field,value
set,Value=100nF & Footprint=*0402*,LCSC,C1525
set,R*,Tolerance,1%
remove,TP*,LCSC,
rename-net,Net-(U1-PA9),,USB_TX
net-class,/USB_*,,USB
```

A spec for `kicad-build` is in `crates/kicad-demos/specs/divider/`: a voltage divider with two resistors and a
header, one of them on the back. Build it with
`cargo run -p kicad-demos --bin kicad-build -- crates/kicad-demos/specs/divider/divider.json -o divider.kicad_pcb`.

## Limits

The writer edits existing items and adds tracks, vias, footprints and board lines. It doesn't add zones or
other drawings yet. KiCad works out some things when it loads a file, such as which net a track joins and
which inner layers a pad flashes on, and the library leaves those to KiCad.

## Thanks

The file format follows KiCad's own documentation of the board file format
(https://dev-docs.kicad.org/en/file-formats/sexpr-pcb/), and where the documentation and KiCad differ, the
library follows what KiCad 10 actually does.

## License

MIT. KiCad is a trademark of the KiCad project; this library is not part of KiCad.
