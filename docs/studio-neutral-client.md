# Brushwork Studio tool access (neutral)

Paint the requested image with this local Brushwork renderer. Use a separate working directory
for your own requests, images and revision store. The renderer uses (x, y) in canvas pixels, from
the top-left. Use only these tools to create the pixels; creating a request file by hand or with
code is fine. Don’t inspect any sibling work directories or other examples or instructions.

Run this command with the tool name and an arguments JSON file:
```sh
python3 "$STUDIO/brushwork_studio_mcp.py" --renderer "$STUDIO/studio_render" --root "$WORK/revisions" call <tool> --json "$WORK/request.json"
```
For a render add `--png "$WORK/preview.png"`. That option writes exactly the image returned by the
protocol; open the PNG with your image viewer. Set `STUDIO` and `WORK` to the absolute paths supplied.
The same command with `call list` prints the tool schema instead of calling a tool.

- `studio_start`: `{"width":560,"height":480,"seed":1207,"ground":"#625a4d"}`.
  Use the run’s supplied dimensions and seed. Returns a revision ID.
- `studio_apply`: `{"parent":"REV","label":"my marks","strokes":[{"tool":"flat","points":[[12,50],[210,60]],"width":45,"color":"#815b44"}]}`.
  Appends 1–48 strokes to the parent; returns a new revision. Calls are ordered.
  Tools: `flat`, `filbert`, `round`, `knife`. Each stroke is a single sweep following the given points.
  `width` is in pixels. Optionally set `widths` to one width per point, or `nib` to
  `{"angle":0.4,"edge":0.24}` (radians, and minimum width as fraction of width). Not both.
  Optional `load` (relief, default 1), `opacity` (coverage, default 1), `pickup` (amount of carried color,
  default 0), `carry` (RGB carried toward the tail), and `alt` (RGB on a few bristles).
  Optional `clip`: `{"points":[[10,0],[220,0],[220,100],[10,100]],"feather":2}` restricts that stroke to an
  authored polygon with a soft edge in pixels. Paths/widths, colors, and layer sequence stay yours.
- `studio_render`: `{"revision":"REV","view":"full"}` or `"thumbnail"`, or `"crop"` with
  `"rect":[x,y,width,height]` wholly inside the image. This tool returns PNG image content +
  the revision and exact SHA-256. It does not edit the revision.
- `studio_branch`: `{"revision":"REV","label":"alternate pass"}`. Makes a named immutable
  revision representing exactly the same painting; apply to it to make a new path without
  changing other versions. You may also apply to an older ID directly.

Return the revision IDs you inspected and the file path of the final full PNG. Keep your exact
requests, decisions if you made them, and revision directory for replay. Use the supplied time,
mark and preview budget. Don’t describe an image you didn’t inspect.
