# Read a brush pull at the join

Keep the path, brush, ink, bristles and canvas fixed. On a long pull, put one short, thin piece between wider
ones. Now ease that piece toward its neighbors. A small change in the width you ask for changes whether the pull
reads as continuous or interrupted. Put the pinch back at intervals and it can become a rhythm worth keeping.

| One pinch | Eased control | Deliberate rhythm |
| --- | --- | --- |
| ![A teal brush pull with one narrow bridge between wide sections](width-before.png) | ![The same teal pull with a shallower, smoother transition](width-after.png) | ![The same teal pull with three repeating narrow bridges](width-rhythm.png) |

Run the exercise with the same brush planner and CPU oil painter the rest of the crate uses:

```sh
cargo run --locked -p brushwork --release --example brush_width -- target/brush-width
```

The first study asks **Mistake or artistic choice?** and locates piece 8 at (396.5, 93.5):
**35 → 11 → 36 px**. The eased study changes just that 11 to 33 px and elicits no prompt. The repeated study
asks the same question on pieces 5, 8 and 11. Retaining those marks is a perfectly valid answer.

## Try it on your own pull

Review the original ordered pieces of a `sweep_path` result before laying them, then paint the same pieces:

```rust
let strokes = brushwork::sweep_path(&path, &sweep);
for finding in brushwork::lessons::review_sweep(&strokes) {
    eprintln!("{finding}"); // the question, piece number, canvas location, widths, and a way to test a correction
}
for stroke in &strokes {
    painting.stroke(stroke, None);
}
```

The rule only asks about a single, sharp reversal in planned width. In a run of three, the two outside widths
must be within a factor of 1.25, the middle must be at most half or at least double both, and both joins must turn
at most 10°. Gaps in the sweep's progress, separate pulls, knife marks and pieces curved within themselves are
not reviewed. For the same pieces, scaling the whole plan preserves the angular and width ratios. Resampling can
change which pieces the report compares. A finding at subpixel scale may not be visible. Masks, bristles and paint pickup can change what actually lands;
this is **not** a pressure measurement, a visual defect detector or an automatic change to the painting.

The Nova Scotia curriculum's [brush-control exercise, p. 11](https://curriculum.novascotia.ca/sites/default/files/documents/resource-files/VA%207%20Painting.pdf#page=11)
uses pressure, brush handling and repeated marks for expression. Zhang Ruitu's
[*Poem by Li Mengyang in running script*](https://asia-archive.si.edu/object/F1982.32/) is the counterexample to a
blanket ban on abruptness: the Freer Gallery notes his sudden pressure changes as part of his personal style.
These sources motivate the exercise, not the software's numeric thresholds. All three painted swatches are original.
