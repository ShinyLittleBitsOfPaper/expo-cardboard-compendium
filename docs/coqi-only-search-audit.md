# Audit: what search reads from `.coqd`

Question: what would search need if only the `.coqi` (plus the cheap parts of `.coqd`) were loaded?
Code audit only (0.0.19); no sizes or timings were measured.

## Stored data read on the search path
| Data | Reader | Used for |
|---|---|---|
| tombstones (all tables) | `GIndex::with_parts` / `table_live` | every query; column length checks |
| `printing.oracle_row` | `GIndex::assemble` (`maps`) | every query (lift oracle to printing, `unique`) |
| `printing.released_at` | `translate` | default sort and `prefer` |
| `oracle.cmc` | `Expr::Mv`, `mv_parity`, `stat`, sort | `mv:`, `pow>mv`, `order:mv` |
| `oracle.extra` (JSON) | hook `keyword` | `kw:` |
| `printing_legal.legalities` | hook `legal` | `f:`, `banned:`, `restricted:` |
| `printing.artist`, `flavor_text` | hook `pstr` (both in `SKIP_AUTO`) | `a:`, `ft:` |

Cheap, no row blocks needed: schema, meta (dicts incl. `formats`, epoch, props) and the key sections
(replace `by_id` for `rowsOf`, `registerSet`, as `peek` does). `rows_by_text` uses only derived columns.
Price predicates read the `prices` overlay, not the card `.coqd`.

Non-search readers that still need rows: `record_json` (every returned card), `info`, `apply_patch`, in-memory index builds (tooling).

## Blockers
1. MTG tables are row blocks (`columnar: false`), so reading one column above decodes that whole table.
2. `.coqi` validation needs `dsha`, a SHA-256 of the whole `.coqd` (0.45 s on the TCL). It needs a trusted stored hash instead (e.g. recorded by sync after verifying the download).
3. `GIndex` takes a `&Store`; it needs a skeleton store (row counts, tombstones, refs, dicts) or a narrower trait.

## If built
Move into `.coqi`: tombstones and `oracle_row` (needs a new ref column kind), `released_at`, `cmc`, keywords,
legalities (distinct-blob dictionary + id per printing), artist, flavor text (likely the largest; could stay
"wait for full open"). This is a `.coqi` format change, so old indexes must be downloaded again and published index deltas must match.
Records would still need on-demand block decode (`peek` by rows instead of keys).

## Verdict
Feasible, but it only speeds up a search made before the full open finishes. slbop's collection load calls
`rowsOf`/`getByKeys` over the whole collection, which `lazy-open-design.md` shows touches most blocks.
So it does not by itself shorten TCL launch. Measure first (stage 4 release log).
