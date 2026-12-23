# Example: check a board

`divider.kicad_pcb` is a 30 x 20 mm voltage divider: a two-pin header and two resistors, one of them on the back.
It is made from `crates/kicad-demos/specs/divider/` with `kicad-build`. `divider-r1-off-board.kicad_pcb` is the
same board with resistor R1 moved 40 mm to the right, off the edge of the board. Only one line differs.

Check the good board:

```
$ kicad-check divider.kicad_pcb
[
  {
    "file": "divider.kicad_pcb",
    "parts_checked": 3,
    "findings": []
  }
]
$ echo $?
0
```

Check the moved one:

```
$ kicad-check divider-r1-off-board.kicad_pcb
[
  {
    "file": "divider-r1-off-board.kicad_pcb",
    "parts_checked": 3,
    "findings": [
      {
        "check": "inside_outline",
        "reference": "R1",
        "message": "R1 at (55.00, 7.00) mm is outside the board outline"
      }
    ]
  }
]
$ echo $?
1
```

With `--github`, the same problem shows on the pull request as an error on the file:

```
$ kicad-check --github divider-r1-off-board.kicad_pcb
::error file=divider-r1-off-board.kicad_pcb,title=kicad-check inside_outline::R1 at (55.00, 7.00) mm is outside the board outline
divider-r1-off-board.kicad_pcb: 3 parts checked, 1 findings
```

The check exits with 1 when it finds a problem, so a CI job fails.
