# Two values, one heron

Look at the throat, not the eye. In the first painting the dark bank joins the bird's bent neck. In the second the
bank joins the water's light family instead. The heron wasn't redrawn, outlined or brightened.

| Before: bank with bird | After: bank with water |
| --- | --- |
| ![A dark heron nearly merges with a dark far bank in a dusk marsh.](notan-before.png) | ![The same heron stands out against a pale sage bank.](notan-after.png) |

![Two-value thumbnails of the same pair, before on the left and after on the right.](notan-masses.png)

## Try it on a shot

1. Pick one edge the story needs: here it is the outside of the neck. Pick one it can lose: the far shore doesn't
   need to compete with the bird.
2. Keep the layout. Put each large shape in either the light family or the dark family. Do this deliberately,
   not by copying every shadow or picking two hues that happen to have the same brightness.
3. Change the wash on **the shape touching that edge**. Leave the subject alone. Compare the two paintings at a
   glance and at thumbnail size. If the new version is too blunt, bring the bank partway back. Camouflage might
   be exactly right for a heron stalking prey; contrast isn't always the goal.

Arthur Wesley Dow teaches this as a composition exercise in [*Composition*, ch. IX–X, 1914](https://www.gutenberg.org/files/45410/45410-h/45410-h.htm):
keep a line design and try different distributions of dark and light (notan). The marsh is an original example,
not a plate from Dow. The small strip is a check on our arrangement, not a formula taken from the book.

## Repaint it

```sh
cargo run --locked -p brushwork --release --example notan -- target/notan
```

[The example](../crates/brushwork/examples/notan.rs) records the scene once per variant and uses the CPU
`paint_frame` entry point with the same shapes, time and seed. Its only changed input is the far bank's
wash. It writes both colour PNGs and a strip made by shrinking the painted frames, then splitting their grayscale
values at the same midpoint. Don't pick a fresh threshold per image: that would hide the change you're studying.
No renderer default changes.
