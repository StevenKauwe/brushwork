# Brushwork Studio: local implementation and refinement

Brushwork is the engine. A [portable technique card](direct-brush-agent.md) helps the
painter choose marks. Studio is a small [stdio MCP server](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
that lets a model apply those marks and inspect the resulting pixels. It works without
a technique card, and a card doesn't change the underlying tools or the engine.

## Start a session

Build the bridge to the existing CPU renderer using the tracked toolchain; it adds no dependencies:

```sh
cargo build --locked --release -p brushwork --example studio_render
```

Configure a local MCP client to launch:

```sh
python3 tools/brushwork_studio_mcp.py \
  --renderer "$PWD/target/release/examples/studio_render" \
  --root "$PWD/target/studio/my-study" serve
```

The launcher, not the model, chooses these paths. There is no HTTP service, provider
credential, arbitrary file, or shell tool. For clients without automatic MCP registration,
the included `call` command starts the same stdio server, negotiates a session, calls one tool,
and checks the result. Use an absolute revision-store directory and a separate one for each study.

```sh
studio() {
  python3 tools/brushwork_studio_mcp.py \
    --renderer "$PWD/target/release/examples/studio_render" \
    --root "$PWD/target/studio/my-study" call "$@"
}
studio list
studio studio_start --json - <<'JSON'
{"width":560,"height":480,"seed":1207,"ground":"#625a4d"}
JSON
```

1. Give the returned revision to `studio_apply` as `parent`, with a pass label and up to 48
   Brushwork strokes. `tool` is flat, filbert, round, or knife; set canvas-space `points` (top
   left origin), pixel `width` and `color` (`#RRGGBB`). Optional `widths` or `nib`
   changes the footprint. Paint knobs are `load`, `opacity`, `pickup`, `carry`,
   and `alt`. An optional polygon `clip` belongs to that stroke. Discover the full
   fields with `studio list`.
2. Give the **new** revision to `studio_render`. Set `view` to `full`, `thumbnail`,
   or `crop` with an in-bounds `rect: [x,y,width,height]`. The MCP response includes
   real `image/png` content and a receipt with the exact revision, dimensions and PNG hash.
   On the command line use `studio studio_render --json render.json --png preview.png`
   and then open that file to inspect the exact returned pixels.
3. Keep the version you saw. To try a different mark, run `studio_branch` with the
   earlier `revision` and a label, or apply directly to an older ID. The old and new
   versions remain available. A branch with nothing painted has different history but
   identical pixels. A taste decision still belongs to the painter, not the server.

Revision files in the launcher's store are an append-only, content-addressed mark log.
Keep the entire store and the exact compiled bridge to replay a version: the canvas
includes the seed, each batch records the parent and marks, and each node records the
bridge executable's SHA-256. Replay regenerates the CPU image. This is same-runtime
replay, not a promise of byte identity after a different compiler/build or across platforms.

Run connection, image, branch, replay, and rejection checks against the actual native renderer:

```sh
python3 tools/studio_mcp_tests.py --renderer target/release/examples/studio_render
```

For a controlled model comparison, give both runs the same subject, limits, exact renderer,
and [neutral tool instructions](studio-neutral-client.md); only the treatment receives the
[technique card](direct-brush-agent.md). Keep raw requests and inspect the returned pictures,
not just the model's explanation. A successful replay is not a taste judgment.

The bridge and server are examples, not part of the default renderer or web app.
No recoloring, smoothing, grading, or heuristic gate is applied.
