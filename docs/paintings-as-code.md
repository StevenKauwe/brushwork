# Paintings as code: the method

A painting here is a program: a list of brushstrokes, laid in passes, that Brushwork renders the same way every time
on the same build. This page is the method for making one from a reference, for any painter. What is particular to a
painter (ground, palette, brushes, the order of passes, what to leave undone) lives in a **handling profile**
(`docs/handling/<painter>.json`) and its lesson (`docs/handling/<painter>.md`), never here and never in the engine.

The two tools:

```sh
cargo build --locked --release -p brushwork-program -p impression
P=target/release/brushwork-program; I=target/release/impression
$P render docs/paintings/<slug>/program.json r01.png      # prints strokes, render_ms, size, sha256
$I compare docs/paintings/<slug>/reference.jpg r01.png --view-deg <profile view_deg> --json r01.json --diag r01-diag.png
```

`render` also takes `--passes <dir>` (the canvas after each pass) and `--reveal <dir> --frames N` (the painting being
painted). `impression` compares at a viewing distance: colour as the eye mixes it from there, the value pattern, and
the kind of marks per area (direction, mark size, fine texture, how many hues). It never rewards matching pixels for
their own sake.

**Judge on the three components and your own eyes, never on the total.** `impression` reports `colour` (the colour
as the eye mixes it from the viewing distance), `value` (the value plan) and `handling` (the marks), and an `overall`
that is only a convenience. A blurred or posterised copy of the reference can score well on colour and value; it
scores badly on handling because it has no marks. A revision that raises colour while handling falls is usually a
step toward a soft copy: look before you keep it.

## 0 · Read the reference before touching a brush

Write down, in the program's `notes` or your decision record:
1. **The first read**: what the picture is about, in one line, and where the eye goes first.
2. **The value plan**: squint (look at `impression`'s thumbnail): three to five value masses and their shapes. Most
   failures are here.
3. **The colour families**: the few colour families and their temperature contrasts. Sample a colour from the
   reference only to start a mixture; then name it after the pigments the profile allows.
4. **The handling**: from the profile and the reference itself, which marks each area wants (long level pulls, dabs,
   dry drags, wet blends), their size relative to the canvas, and where the ground shows.

## 1 · Plan in passes

Take the pass order from the profile. A pass has one job and is judged on it. A common order:
1. **Ground**: the toned ground and the canvas (`canvas.ground`, `weave`).
2. **Lay-in**: the value masses in their middle colours, broad and thin (`fill` over regions; low `load`). Stop when
   the thumbnail reads.
3. **Body passes**: the profile's working marks (broken colour `scatter`, wet blends, level pulls), area by area,
   largest areas first. Set `dry: true` on a pass that starts a new session (wet-on-dry, as on another day).
4. **Accents**: the few decisive touches the profile allows. Fewest strokes, biggest effect.

Regions (`regions`) are scaffolds: name each mass once and reuse it to clip strokes and feed generators. Generators
(`fill`, `scatter`) take a seed; each touch's seed comes from its place, so you can grow a region without the other
strokes moving. A generator's `colors` are weighted, so one `scatter` can lay a field of broken colour; its `alt`
loads a second colour on some bristles of every touch (how many: the brush's `alt_share`).

Generators are for fields. Where the drawing is the point (an edge that turns a form, a figure, a boat, the line of a
bank), lay explicit `stroke`s with their own paths and widths: a few placed strokes carry a picture that thousands of
scattered ones cannot.

## 2 · The loop

```
plan → write the program → render → impression → look → one revision → repeat
```

- **One change per revision**, aimed at the weakest component or the worst cells in the report, in this order of
  priority: value structure, then colour, then handling. A painting whose values are wrong is not rescued by
  brushwork. Never trade handling away for colour: fix colour with the colour of strokes, not by making them
  smaller, softer or more numerous.
- **Look as well as measure.** Open the diagnostics image (reference | painting | heat map) every revision and the full
  painting every few. The metric points at where; you decide what.
- **Keep the better version.** Copy the program before a risky change (`program.r07.json`); if the change made the
  thing it was aimed at worse, go back.
- **Record each revision** in the decision record: intent, evidence (component scores and the cells), keep or revert.
- **Stop** at the stroke and time budget the profile or the brief gives, or when three revisions in a row move no
  component by more than 0.005 and the look agrees.

## 3 · Efficiency

Fewer, better strokes. A generator that covers an area in 300 touches beats 300 hand-placed ones unless placement
is the point. Report the final stroke count and render time from `render`. Leave the ground showing where the
profile says it shows: paint not laid is the cheapest stroke.

## 4 · Replay and animation

The program is the painting. `render` twice gives the same bytes on the same build; record the sha256 it prints.
`expand` writes every stroke explicitly (the canonical form, with each stroke's seed): edit that to animate (reveal a
prefix, move points, change colours). Strokes that work into wet paint (`wet`) or catch the paint below (`tooth`)
depend on what is under them; that is paint behaving as paint.

## 5 · A new painter

Write `docs/handling/<painter>.json` (grounds, palette, brushes, pass orders, rules, viewing distance) and its lesson
with sources. Nothing else changes: the engine, the program format, the metric and this loop are the same for
everyone. If the painter needs a way of laying paint the engine does not have (a transparent glaze, say), that is an
engine capability for everyone, built and tested on its own, not a painter-specific switch.
