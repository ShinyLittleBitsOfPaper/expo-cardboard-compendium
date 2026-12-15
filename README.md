# expo-cardboard-compendium

A Rust toolchain and Expo module for fast, offline, Scryfall-syntax card search on a phone.

- `coqc` compiles Scryfall bulk card data into a compact, lossless dataset (`.coqd`), a search index (`.coqi`),
  a price overlay, and small daily patches/deltas for each (see `docs/`).
- `coqc-engine` (library `coqe`) opens those files, searches, looks up cards and applies updates behind a one-function C ABI.
- `modules/expo-cardboard-compendium` is the Expo module (TypeScript API, Android, iOS) over that engine. Unbuilt scaffold; see `docs/engine.md`.

Unofficial; see `NOTICE.md`.

**Naming.** *Cardboard Compendium* is the Expo module / repo. The `coq*` names (the file formats, `coqc`, `coqc-format`,
`coqc-engine`) are deliberately not tied to Magic: the format, index, patches, sync and engine are schema-driven and work with any
structured JSONL dataset (`docs/generic.md`). Magic is one dialect (`coqc-mtg`: Scryfall ingest, Scryfall search syntax, MTGJSON
prices); data sources are described in `docs/adapters.md`, publishing in `docs/release.md`.

## Quick start

Needs Rust 1.85+ (`rustup`), and `curl` for the fetch script.

```sh
cargo test                                   # unit + pipeline tests (fixtures included)
cargo build --release

scripts/fetch-bulk.sh data                   # real default_cards -> data/default-cards.json[l]
./target/release/coqc compile data/default-cards.jsonl -o data/cards.coqd --source-date 20261022
./target/release/coqc verify  data/cards.coqd data/default-cards.jsonl   # must print 0 mismatches
./target/release/coqc inspect data/cards.coqd

# next day: stable row ids come from the previous file
./target/release/coqc compile data/new.jsonl -o data/cards2.coqd --prev data/cards.coqd
./target/release/coqc diff data/cards.coqd data/cards2.coqd
```

Add `--progress` for progress lines on stderr and `--breakdown` for an estimate of how much each
residual key contributes to the stored size (slower; recompresses per key).

No network? `coqc synth 100000 data/synth.jsonl [--day N]` writes Scryfall-shaped fake data
(~350 MB) for timing and churn experiments. Its numbers are indicative only.

## Daily pipeline (and patches)

```sh
scripts/daily.sh                 # fetch -> compile on top of the latest release -> patch -> verify the patch
```

Keeps `data/daily/releases/cards-YYYYMMDDHHMM.coqd` and `patches/<old>-to-<new>.coqp`. By hand:
`coqc patch old.coqd new.coqd -o p.coqp`, `coqc apply old.coqd p.coqp -o new.coqd` (verifies SHA-256).

See `docs/roadmap.md` for what is planned next (data pipeline, client sync, engine gaps).

## Layout

- `crates/format`: `coqc-format` (generic: schema, columnar `Store`, COQD container, COQP patches, price tables, the generic search index and `.coqi`, `Dialect` trait; no Magic knowledge)
- `crates/format/src/schema.rs`, `table.rs`, `coqd.rs`: generic schema, columnar table store, and the COQD v3 container (`coqd.rs` header documents the layout); `patch.rs`: COQP v2 row patches over stores
- `crates/generic`: `coqc-generic` (schema-driven dialect for any dataset: `ingest.rs` JSONL + overlays, `query.rs` query language, `demo.rs` synthetic books; docs/generic.md)
- `crates/mtg`: `coqc-mtg` (the Magic dialect: record types `types.rs` (`Dataset`, the ingestion working shape), `tables.rs` (schema + Store bridge), index columns/predicates `gindex.rs`, query tree `query.rs`, Scryfall ingestion `ingest.rs`, MTGJSON price ingestion `prices.rs`, Scryfall query syntax `parse.rs`, card JSON `json.rs`, `synth.rs`)
- `crates/compiler`: `coqc` (library + CLI)
- `crates/format/src/{gindex,search,coqi}.rs`: generic index evaluator, text-index primitives, `.coqi` serialization + deltas (docs/search.md)
- `crates/mtg/src/prices.rs`: price overlay (a columnar `.coqd`) (docs/prices.md); `scripts/daily-prices.sh`
- `scripts/fetch-bulk.sh`: bulk download with Scryfall-friendly headers; skips when updated_at is unchanged
- `docs/format.md`: file format spec; `docs/phase0.md`: findings, open questions, next steps

## Guarantees (tested)

- **Lossless**: every key Scryfall sends survives, including unknown future keys. Typed
  fields are the ones an engine will index; everything else is kept as residual JSON.
  `coqc compile` aborts if any card fails to rebuild; `coqc verify` re-checks a finished file.
  `null` and absent keys are treated as equal. `prices` is dropped by default
  (`--keep-prices` to keep it).
- **Deterministic**: same input and flags give byte-identical output (pinned zstd, sorted keys).
- **Stable row ids**: with `--prev`, existing cards keep their rows, new ones are appended,
  removed ones become tombstones. `--rebase` starts a new epoch.

## Exchanging bundles with Claude

```sh
scripts/package-bundle.sh                          # -> bundles/expo-cardboard-compendium-<ver>-<N>.tar.gz
scripts/ingest-bundle.sh ~/Downloads/<bundle>.tar.gz [--prune]   # then moves it to ~/Downloads/archive
```

`package-bundle.sh` packs tracked plus untracked-but-not-ignored files (never `target/`, `data/`,
`bundles/`) and bumps the package number in `.bundle-seq`. `ingest-bundle.sh` refuses to run with
uncommitted changes, copies the bundle over the tree, lists tracked files the bundle dropped
(`--prune` deletes them) and leaves your ignored and untracked files alone. Commit before ingesting
so the bundle's changes show up as one `git diff`. Needs GNU tar.


Compile scope: all printings with an oracle_id, including digital-only and art_series (`--skip-digital` / `--skip-art-series` to drop them). Search must hide extras/funny/memorabilia by default like Scryfall (TODO).
