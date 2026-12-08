# Concept map — magic-context model pin/bundle + `/data` storage routing

Status: map verified programmatically (see "Verification" at the end).
Layout: two lanes (left = build-and-load pipeline; right = image env → `/data`
volume) over a full-width offline-caveat panel, then a legend/assumptions block.
Glyph set: single-width box-drawing only (`─ │ ┌ ┐ └ ┘ ▼ ◀ ┄`).
**Verified maximum column width: 99 columns** (limit 100; ideal 80 not reached
because the two-lane layout needs the second lane).

```text
  ┌────────────────────────────────────────────────────────┐
  │MODEL PIN (immutable commit)                            │
  │repo: Xenova/all-MiniLM-L6-v2                           │
  │commit: 751bff37182d...abad9                            │
  │license: Apache-2.0 (model card)                        │
  │required set (q8 only), sha256 per file:                │
  │  config.json              650 B                        │
  │  tokenizer.json        711661 B                        │
  │  tokenizer_config.json    366 B                        │
  │  onnx/model_quantized.onnx 22972370 B                  │
  │  dtype=q8  (pin embedding.local_dtype)                 │
  │total 23685047 B (22.59 MiB)                            │
  └────────────────────────────────────────────────────────┘
                              │
                              ▼
  ┌────────────────────────────────────────────────────────┐
  │third_party/magic-context-model/                        │
  │pin.json: files[path/url/size/sha256]                   │
  │module extension:                                       │
  │  for f in files: ctx.download(                         │
  │    url=f.url, output=f.path,                           │
  │    sha256=f.sha256)                                    │
  │  -> @magic_context_model//:model                       │
  │  alias tags=[manual] (skip //... DL)                   │
  └────────────────────────────────────────────────────────┘
                              │                                      ┌────────────────────────────┐
                              ▼                                      │//core:opencode_image       │
  ┌────────────────────────────────────────────────────────┐         │tag: harness/opencode       │
  │pkg_tar: explicit files = {label: dest}                 │         │env = {                     │
  │  dest <PLUGIN_ROOT>/models/                            │         │  MAGIC_CONTEXT_            │
  │       Xenova/all-MiniLM-L6-v2/...                      │         │    STORAGE_DIR:            │
  │  keeps onnx/ (srcs flattens it)                        │         │      "/data"               │
  │  model lives OUTSIDE the /data volume                  │         │}                           │
  └────────────────────────────────────────────────────────┘         └────────────────────────────┘
                              │                                                    │
                              ▼                                                    ▼
  ┌────────────────────────────────────────────────────────┐         ┌────────────────────────────┐
  │RUNTIME: transformers.js 4.3.0                          │         │/data (volume)              │
  │env.localModelPath=<pkgroot>/models/                    │◀┄┄store┄│writable mount              │
  │env.cacheDir=<storage>/models                           │         │plugin SQLite,              │
  │storage = /data (from image env)                        │         │locks, models/              │
  │optional first-boot seed to skip HF:                    │         └────────────────────────────┘
  │  /data/models/Xenova/...  -> symlink                   │
  │  /data/models/.pooling-metadata/                       │
  │    6f1b7d47...1bdb/resolution.json                     │
  └────────────────────────────────────────────────────────┘



  ┌──────────────────────────────────────────────────────────────────────────────────────────────┐
  │OFFLINE CAVEAT: this design does NOT force offline                                            │
  │- plugin passes no revision -> runtime uses 'main'                                            │
  │- allowRemoteModels = true (transformers.js default)                                          │
  │- complete bundle => no fetch in the normal path                                              │
  │- strict zero-fetch => block egress or patch plugin                                           │
  └──────────────────────────────────────────────────────────────────────────────────────────────┘
LEGEND
 ─ │    data / payload edge (build step or load path)
 ┄ ┆    config / path relation (no payload carried)
 ▼ ▶    arrowheads; direction of flow or dependency
 ┌ ┐ └ ┘  box corners;  │ box sides
 [manual] Bazel tag: excluded from `bazel build //...`
 <...>    substitution: PLUGIN_ROOT, storage

ASSUMPTIONS
 - <PLUGIN_ROOT> = staged plugin dir containing dist/
 - storage = MAGIC_CONTEXT_STORAGE_DIR, routed to /data
 - q8-only bundle; pin `embedding.local_dtype` to q8
 - /data is a writable volume; the model stays outside it
 - one sha256 per file; the apex commit is immutable
 - VERIFY exact plugin root layout and volume mount in deploy
```

## Reading the map

- **Left lane (solid `│ ▼`)** is the payload/build-and-load chain: the pinned
  four-file model set → the `third_party/magic-context-model` module extension
  (`ctx.download` once per file, each verified by `sha256`) → a generated
  `filegroup` exposed as `@magic_context_model//:model` (alias tagged `manual`)
  → `pkg_tar` with an explicit `files = {label: dest}` map into
  `<PLUGIN_ROOT>/models/Xenova/all-MiniLM-L6-v2/...` → transformers.js discovers
  it via the default `env.localModelPath = <pkgroot>/models/` and also checks
  `env.cacheDir = <storage>/models`.
- **Right lane (solid `│ ▼` + dashed `┄ ◀`)** is configuration, not payload:
  `//core:opencode_image` (`harness/opencode`) sets
  `MAGIC_CONTEXT_STORAGE_DIR=/data`; the plugin uses that value **verbatim** as
  its storage root, which is a writable `/data` volume. The dashed `store` edge
  means "the runtime's `cacheDir` path is supplied by this storage value"; no
  bytes move along it.
- **Model vs volume separation.** The model bytes live under `<PLUGIN_ROOT>`,
  independent of `/data`. Therefore a volume mounted at `/data` cannot mask the
  model itself; it can only mask the optional pre-seeded `/data/models` symlink
  and pooling metadata. First-boot seeding is optional and only needed for a
  strict zero-HF-request guarantee.
- **Offline caveat panel** is a first-class part of the design: the plugin does
  not pass a `revision` (runtime default `main`) and does not disable
  `allowRemoteModels`. A complete bundle avoids fetches in the normal path, but
  hard offline requires an egress block or a small plugin patch.

## Verification

The diagram was generated on a fixed-width canvas (never hand-aligned) and
checked with a script:

- max line length: **99** (asserted `<= 100`);
- tabs: none; all glyphs single-width (ASCII + `─│┌┐└┘├┤┬┴┼▼▲▶◀┄┆` only);
- 7 boxes scanned; every top/bottom border is an unbroken `┌─┐`/`└─┘`, every
  content row has `│` at both edges (no side gaps);
- every vertical arrow (`▼`) sits on a computed box-center column (30 or 83);
- the horizontal `◀┄┄store┄` string fills its 9-column gap exactly and lands on
  content rows of both connected boxes (not on a border);
- leading blank canvas rows stripped; every line `rstrip()`-ed.
