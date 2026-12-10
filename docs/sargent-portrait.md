# Direct oil portraits: a brush study after Sargent’s teaching

*At the Studio Window* is one original Brushwork painting, shown at three points on the
same canvas. Start with the broad areas of tone; give the cheek a loaded pull that turns
into shadow; save the small contrasts until the head already reads. This is a studio
exercise, not a copy of a Sargent picture or a claim to reproduce his exact handling.
For the subject-agnostic version and its revision loop, see the [agent field lesson](direct-brush-agent.md)
and [Studio MCP tools](studio-mcp.md).

| 01 · Lay in the masses | 02 · Turn the planes | 03 · Place the accents |
| --- | --- | --- |
| ![A left-facing head, neck and coat in broad tones, no drawn features](sargent-01-masses.png) | ![The same portrait with a broad lit cheek, a muted scarf and a fading rear shoulder](sargent-02-planes.png) | ![The finished portrait with a selective near eyelid, nostril, and small hits of light](sargent-03-accents.png) |

## What we know, and how we know it

- **The studio testimony.** In [Evan Charteris, *John Sargent* (1927), p. 29 and ch. XXIII, pp. 181–188][charteris],
  William James recalls Sargent explaining why he established the middle values before
  going to the lightest lights and darkest darks. Julie Heyneman describes generous
  quantities of mixed paint, thick brushes that would hold it, and a few early marks
  locating the hair, dress, and where light turns to shadow. She remembers a large loaded
  brush replacing several cheek marks with one simpler plane. Charteris also reproduces
  Sargent’s note to her: paint the half-tones thickly and work adjoining passages into one
  another rather than stopping at the join. Henry Haley’s account has him overlap the
  background with the hair and flesh and step back repeatedly. These are accounts of
  particular lessons, not one compulsory order for every painting.
- **The paint itself.** The Met’s [examination of *Madame X*][madame-x] found revisions to
  the profile, ear, arms, and background; Sargent himself describes one background repaint
  in a letter quoted there. Direct handling isn’t a promise to finish a portrait in one pass.
  In *Mrs. Hugh Hammersley*, [the Met’s cross-section study, p. 175][hammersley] identifies
  transparent red paint, adjusting layers in some passages, and light scumbles that make the
  velvet pile catch the light. That is material evidence for one gown, not a prescription
  for all cloth, a record of each brush stroke, or the palette used for our picture.
- **Our reconstruction.** The sitter, illumination, pose, palette, flat/filbert/round
  assignments, widths, and order of marks below are authored for this example. Neither
  museum image is an input. Brushwork approximates the appearance of paint laid over a
  neighbor; it does not reconstruct a wet oil film, tube pigments, or Sargent’s hand pressure.

## Paint the whole picture

**01 · Establish the big tones before the features.** Tone the canvas and use the face’s
largest middle value to place the forehead and cheek. Block the hair and coat against the
ground. Place the division *through* the face where it turns from the light, not just the
silhouette. Do not spend the darkest paint on an eye line yet. Step back or shrink the image:
the tilt and turn should be intelligible without an eye or mouth. If the head is wrong, repaint
a mass before decorating it.

In this example the large flat background pulls use low relief (`load: 0.28`); the mass
brush is a round-ended filbert with `load: 0.40`. They make the main areas of value, not
a precise outline. Light enters at the left and the lower right coat stays close to the ground.

**02 · Put paint on the brush, then shape the mark.** Mix the lit cheek and the darker
turn separately. Use a brush wide enough to state the main plane. Pull across the cheek
and slightly *into* the next half-tone; avoid building the plane from thin adjacent stripes.
Repeat the logic at the forehead/hair boundary: bring hair into the flesh in selected
places rather than circling the hair with a dark line. Keep the nose-profile edge where
it tells you the shape. Pass some of the background color back into the rear shoulder
until the edge recedes. A quiet edge is not the same as an out-of-focus image.

The lit cheek is one 72 px `Tool::Filbert` sweep from `[235, 282]` to `[320, 306]`,
with `load: 1.10`. It carries a little of a chosen warmer shadow into the latter part
using `Picked::Along`. The sash is two broad muted pulls. A lightly covering flat is
turned on its edge for the lighter fold; `Width::Nib` makes the same tool narrower
when drawn along its edge and wider when drawn across it. Look for that small change in
the fabric before adding any highlight. There is no outline around the scarf.

**03 · Reserve precisely placed accents.** Use a smaller brush only when it does a job the
large one cannot. Place the near eyelid and nostril rather than tracing both sides of
every form. Give the nose and lower lid one short light touch. The lit fold of the coat
stays quieter than the face. Compare stages 02 and 03 at thumbnail size: the tiny contrasts
change where you look, not the breadth of the face.

Here the round brush is mostly 3–7 px wide, with `load: 1.34`, no pickup, and a tapered
width where the eyelid turns. The final fabric and hair marks are quieter flat strokes;
not all late paint is a highlight. The back shoulder still merges into the background.

## Run and vary it

```sh
cargo run --locked -p brushwork --release --example sargent_portrait -- target/sargent-portrait
```

The [example][code] saves three 560 × 720 RGB PNGs from the **same** CPU painting in order.
It uses `Painting::stroke` and `sweep_path` with fixed brush seeds. Shape masks restrain the
early masses; the crossings at the hairline and rear shoulder are brush strokes laid over
those masses. The example doesn’t change defaults or recolor a picture.

To study one variable, change only the cheek `load` (try `0.40` against `1.10`) and
rerun. In Brushwork, `load` changes paint relief; `opacity` sets coverage independently.
Then reset it and change only the cheek’s neighbor color to its own starting color. The
chosen color carried by `Picked::Along` is an explicit studio decision, not sampled wet
oil. Compare where the plane starts to turn. Don’t use the numerical values as an oil recipe.

[charteris]: https://archive.org/stream/johnsargent00char/johnsargent00char_djvu.txt
[madame-x]: https://www.metmuseum.org/essays/revealing-madame-x
[hammersley]: https://www.metmuseum.org/met-publications/shibayamamahoncentenocaro-metropolitan-museum-journal-v-53-2018
[code]: ../crates/brushwork/examples/sargent_portrait.rs
