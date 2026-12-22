# Fast first page: on-demand block decode (stages 1 and 3 done)

## Problem
slbop on a TCL T602DL: native open 2.9 s before the first collection page can draw (decode 2.0 s, sha 0.45 s
beside it, keys 0.16 s, coqi 0.22 s; overlay attach untimed). The first page needs 60 cards.

## Measured (data 202612211006, x86, 1 core, a 2913-card collection)
- Full read_store 360 ms. `printing` is 470 blocks, zstd 174 ms + rows 192 ms; `oracle` 154 blocks, 18 + 22 ms.
- 60 cards (picked by acquired value) touch 50/470 printing blocks, at most 60/154 oracle blocks: ~15% of decode.
- All 2913 cards touch 316/470, so this only helps small fetches.
- Phone figures (first page under 1 s) are extrapolated, not measured.

## Approach: peek, then full open
Do NOT make `Store` lazy; search, filter and index code stay unchanged.
1. `peek(dir, ids) -> record JSON`: a short-lived reader, independent of the Engine and its lock.
   - read the file, parse schema, meta (dicts, props) and block tables;
   - look up each id's printing row in the file's key section;
   - decode those `printing` blocks, plus the same blocks of `printing_legal`;
   - follow their oracle refs to the `oracle` and `oracle_ranks` blocks;
   - build a small Store of just those rows (refs remapped) and run the normal record builder.
2. The full open starts after the peek returns, so they don't compete for cores. `getRows` uses the engine once it is open.

## Key lookup: no sidecar
The COQD file already stores an uncompressed `(key[16], row u32)` section per keyed table, sorted by key then row,
tombstones included. `peek` binary searches it, so nothing extra is written and nothing can go stale.

## Failure behaviour
Any peek error falls back to today's path (await the open). No data format change.

## Verified (stage 1)
- A record reads only its printing row, that row of `printing_legal`, and the oracle row with its `oracle_ranks`.
- The record JSON holds no prices. Attaching the prices overlay took 13 ms on x86 (phone not measured).
- Block size comes from the section header, not a constant. Block hashes are not checked by `peek`.
- `peek`'s buffers are all dropped when it returns, so a following full open does not stack on them.

## Measured (data 202612211006, x86, 1 core)
`peek` of 60 ids: 80-86 ms. Full open without a `.coqi` (index built): 1.5-1.7 s, of which decode 390-480 ms.
The 60 ids are spread evenly, so they touch about 60 different printing blocks. 2900 ids: 840 ms.
Records matched `getByKeys` exactly in each run. Phone times are not measured.

## Stages
0. slbop: call the native open before the memory diagnostic; log overlay attach times. Done.
1. Engine: `peek`, equality test, `examples/peek_bench.rs`. Done.
2. Dropped (no sidecar).
3. Module API `peek` (absent on old modules); slbop uses it in the first-page hydrate while the open is pending. Done; needs a module release.
4. TCL release log: compare time to first page.

Not doing now: packed string columns, a decoded cache file, per-column loading.
