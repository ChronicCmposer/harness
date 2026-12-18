---
name: ascii-concept-maps
description: Use when asked to draw an ASCII concept map, monospace architecture diagram, box-drawing diagram, lineage tree, or control/data-plane map, especially with a hard column limit (e.g. 140 columns). Covers layout selection, canvas-based construction, glyph and legend conventions, and width/alignment verification.
---

# ASCII concept maps

Produce diagrams that stay readable in any monospace font, survive copy-paste,
and never exceed the stated column limit. The failure modes are always the
same: ragged centering, arrowheads stamped onto borders, mixed glyph
vocabularies, and lines that drift past the limit. Prevent them by building on
a fixed-width canvas and verifying before output — not by typing art by hand.

## 1. When to use / not use

Use for:

- concept maps, mind maps, taxonomy trees, lineage / descent diagrams;
- architecture diagrams: pipelines, planes, fan-out/fan-in, queues, control
  and data separation;
- comparison matrices and "which component does what" maps;
- any request that says "ASCII", "monospace", "box-drawing", "concept map",
  or "≤ N columns".

Do not use for:

- charts whose value is quantitative precision (use a real chart);
- GUI screenshots or image mockups; this is text;
- a simple list or one or two arrows (plain prose is clearer).

If the user says **"pure ASCII"**, switch to the ASCII glyph set (§4).
Otherwise box-drawing is preferred; it is still pure monospace.

## 2. Non-negotiable rules

1. **One fenced code block.** Language tag `text`. No tabs, no proportional
   labels, no wide glyphs (emoji, CJK, full-width punctuation).
2. **Hard column limit.** Default 140 (up to 140). Compute every line; `rstrip()` all
   lines; assert `len(line) <= limit`.
3. **Continuous borders.** Every content row of a box must begin and end with
   `│`; top/bottom rows must be unbroken `┌─┐` / `└─┘`.
4. **Arrowheads get their own row.** Put `│` on a stem row, then `▼` on the
   next row, then the plain box border. Never stamp `▼▶◀▲` onto `─` or a box
   outline.
5. **One alignment grid.** Boxes share fixed left edges and widths, or follow a
   documented column plan. All impact/label rows start at the same columns —
   never center each row independently.
6. **One glyph vocabulary.** Do not mix `->` with `▶`, or `+` boxes with
   `┌` boxes, in the same diagram.
7. **Legend defines everything.** Every glyph and every edge type used must be
   defined in the diagram's own legend.
8. **Assumptions live inside the diagram.** A standalone map carries its own
   simplifications, caveats, and quantity definitions in a panel. Do not hide
   essential meaning in surrounding prose.
9. **State semantic changes.** If this map follows an earlier one, either match
   its edge meaning or say explicitly that the meaning changed (e.g. "parent
   edges = influence; here = data flow").
10. **Verify, then emit.** Run the checklist in §8 before answering.

## 3. Pick the shape before drawing

| Content | Layout |
| --- | --- |
| One central idea with peer branches | hub-and-spoke (fan-out) |
| Ordered stages / request lifecycle | layered pipeline (vertical or horizontal) |
| Taxonomy / lineage / inheritance | tree with `├─`, `└─` connectors |
| Control vs data, or request vs ops | two stacked planes + sidebar |
| Compare N options on the same axes | aligned columns or panels |
| Evolution over releases | left-to-right timeline bands |
| Map-reduce / distributed system | hub → scheduler → workers → aggregator, with a feedback lane |

Prefer **vertical** flow when labels are long; prefer **horizontal** flow when
there are few stages and many parallel branches. When in doubt, stack labelled
panels inside one code block: `HEADER` / `PLANE A` / `PLANE B` / `LEGEND` /
`ASSUMPTIONS`.

### Sizing arithmetic

For `n` equal columns of width `w` and gap `g`:
`n*w + (n-1)*g <= limit`.

| Columns | Width | Gap | Total (140) |
| --- | --- | --- | --- |
| 5 | 26 | 2 | 138 |
| 4 | 33 | 2 | 138 |
| 3 | 44 | 2 | 136 |
| 2 | 68 | 2 | 138 |

Declare the grid (left edges and widths) in the script, then derive stem
columns as `left + width // 2`. Never eyeball a stem position.

## 4. Glyph vocabulary

Use one set per diagram.

**Box-drawing (preferred):**

```
corners/junctions : ┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼
segments          : ─ │
arrows            : ▼ ▲ ▶ ◀
dashed control    : ┄ (horizontal)  ┆ (vertical)
```

**Pure ASCII:**

```
corners/junctions : + + + + + + + + +
segments          : - |
arrows            : v ^ > <
dashed control    : ~ (horizontal)  : (vertical)
```

Conventions that keep meaning clear:

- **solid** `─ │` = data plane / payload path;
- **dashed** `┄ ┆` = control plane / signals / telemetry / re-plan;
- label every non-obvious edge with a predicate (`text embeddings`,
  `timestep`, `retry`, `re-plan`), placed on the edge row, not floating.
- A bidirectional edge is `◀── label ──▶`; a break in lineage can be marked
  `[break]` or a dashed segment, defined in the legend.

## 5. Build on a canvas (Python)

Manual alignment is the main source of defects. Build the whole diagram in a
character matrix, then render. This recipe is deliberately dependency-free.

```python
W, H = 140, 200
canvas = [[" "] * W for _ in range(H)]

def put(r, c, s):
    for i, ch in enumerate(s):
        if 0 <= r < H and 0 <= c + i < W:
            canvas[r][c + i] = ch

def box(r, c, w, lines, align="center"):
    """Draw a w-wide box; returns the next free row."""
    assert all(len(ln) <= w - 2 for ln in lines), [len(ln) for ln in lines]
    put(r, c, "┌" + "─" * (w - 2) + "┐")
    for i, ln in enumerate(lines):
        body = ln.center(w - 2) if align == "center" else ln.ljust(w - 2)
        put(r + 1 + i, c, "│" + body + "│")
    put(r + len(lines) + 1, c, "└" + "─" * (w - 2) + "┘")
    return r + len(lines) + 2

def stem(r, c, arrow="▼", label=""):
    """Vertical connector: stem row, then arrow row."""
    put(r, c, "│")
    put(r + 1, c, arrow)
    if label:
        put(r, c + 2, label)
    return r + 2

def emit():
    out = ["".join(row).rstrip() for row in canvas]
    bad = [(i, len(s)) for i, s in enumerate(out) if len(s) > W]
    assert not bad, bad
    return "\n".join(out).rstrip() + "\n"
```

Horizontal edge between boxes: compute the gap in characters, then place a
string of exactly that length. Example for a 15-column gap:
`"◀── latents ──▶"` must be exactly 15 characters; otherwise the border moves.

For a hanging label row under a box, place each label at the box's left edge
(a fixed column), not at `left + (width - len(label)) // 2`. The former keeps a
single grid; the latter produces ragged centering.

## 6. Layout patterns

### Hub and spokes

```
              ┌──────────────────────┐
              │      CENTRAL IDEA    │
              └──────────┬───────────┘
        ┌────────────────┼────────────────┐
        │                │                │
        ▼                ▼                ▼
  ┌──────────┐     ┌──────────┐     ┌──────────┐
  │ BRANCH 1 │     │ BRANCH 2 │     │ BRANCH 3 │
  └──────────┘     └──────────┘     └──────────┘
```

### Lineage / taxonomy tree

```
 ROOT
  ├─ category A
  │   ├─ item A1
  │   └─ item A2
  ├─ category B
  │   └─ item B1
  └─ category C
     └─ item C1
```

### Two planes with a feedback lane

Stack `CONTROL PLANE` and `DATA PLANE` headers, put the orchestration boxes in
the main column, and run a dashed lane at the far left or right back from the
aggregator to the planner. Keep the lane in a dedicated column (col 0 or the
last free column) so it never crosses box interiors.

### Dashed vs solid in one map

```
 ┌──────────┐   solid = payload   ┌──────────┐
 │ PRODUCER │────────────────────▶│ CONSUMER │
 └──────────┘                     └──────────┘
        ▲
        ┆ dashed = cancel / re-plan
```

## 7. Labels, legends, and standalone notes

Every finished diagram ends with:

```
 LEGEND
  ─ │  data-plane edge (payload)
  ┄ ┆  control-plane edge (re-plan / cancel / telemetry)
  ▼ ▲ ▶ ◀  arrowheads (own row, never on a border)
  ┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼  junctions
  [simplified] = deliberate abstraction
```

Add, in the same block:

- **Assumptions / simplifications panel.** State what the drawing abstracts,
  what a box actually represents, and any quantity that is easy to conflate
  (e.g. instance count vs concurrent requests vs active workers).
- **Uncertainty flag.** Mark unverified claims with `VERIFY` or `[unverified]`
  rather than asserting them.
- **Quantity definitions.** If the map has counts, say whether they are
  instances, logical agents, or concurrent requests.

## 8. Verification checklist

- [ ] One fenced block, `text`, no tabs, no wide glyphs.
- [ ] Every line `rstrip()`-ed and `<=` the limit (assert, do not eyeball).
- [ ] Box borders continuous on every row (`│` at both edges).
- [ ] No arrowhead on a `─` or border row; stems land on computed centers.
- [ ] Horizontal edge strings exactly fill their gap.
- [ ] One grid: fixed left edges / widths; no ragged per-row centering.
- [ ] Labels fit inside their boxes (asserted against inner width).
- [ ] Legend defines every glyph and edge type actually used.
- [ ] Assumptions, simplifications, and quantity definitions are inside the
      diagram.
- [ ] Edge semantics match the parent diagram, or the change is stated.
- [ ] Wide/ambiguous glyphs (`→`, `←`, emoji, CJK) are absent unless the whole
      vocabulary is ASCII and explicitly defined.

## 9. Anti-patterns

- Stamping `▼` onto a box top border with `┌────▼────┐`.
- Mixing `->`, `→`, and `▶` in the same figure.
- Centering each label independently, producing a ragged left edge.
- Drawing five boxes with no edge labels (a box list, not a map).
- Putting caveats or "not to scale" in prose outside the diagram.
- Using `+` corners together with `┌` corners.
- Hand-counting spaces instead of using a canvas; the first edit breaks it.
- Overflowing the column limit by one or two characters on long labels.

## 10. Output shape

Default to a single fenced `text` block containing the diagram, legend, and
notes. Add prose only if the user asked for explanation; otherwise a single
verification or source line after the block is enough. If the user gave a
column limit, the block must satisfy it exactly, including long note lines.
