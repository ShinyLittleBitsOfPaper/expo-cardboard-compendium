# Fast first page: on-demand block decode (design, not implemented)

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
   - look up each id's printing row in the key sidecar;
   - decode those `printing` blocks, plus the same blocks of `printing_legal`;
   - follow their oracle refs to the `oracle` and `oracle_ranks` blocks;
   - build a small Store of just those rows (refs remapped) and run the normal record builder.
2. The full open starts after the peek returns, so they don't compete for cores. `getRows` uses the engine once it is open.

## Key sidecar (`cards.coqk`)
Sorted `(uuid[16], row u32)`, about 2.4 MB, binary searched. Header: a hash of the printing block table (which
holds per-block hashes), so staleness is detected without hashing the whole file. Written after sync/patch and
after a full open that finds it missing or stale. Missing or stale: peek returns "unavailable".

## Failure behaviour
Any peek error falls back to today's path (await the open). No data format change.

## To verify before building
- Does the record builder read other rows (all printings of an oracle card, set tables)? If so, peek needs them or
  the first page needs a narrower record.
- Does the first page need the prices overlay? It is columnar (whole-table decode): time it.
- Refs from `printing` to `oracle`, and that the legal/ranks tables are row-parallel.
- Patched files keep 256-row blocks (lookup must use the block table, not `row / 256`, if not).
- Memory while the full open follows a peek (peek's Store must be dropped first).

## Stages
0. slbop: call the native open before the memory diagnostic; log overlay attach times.
1. Engine: peek plus a test that its JSON equals `getRows` on the full engine for the same ids. Benchmark.
2. Sidecar write/read and staleness tests.
3. Module API (absent on old modules), then slbop uses it in the first-page hydrate while the open is pending.
4. TCL release log: compare time to first page.

Not doing now: packed string columns, a decoded cache file, per-column loading.
