//! Stateless file helpers for the sync layer (no open engine needed): streaming SHA-256 and zstd decompression to a
//! file. They exist so the TypeScript side can verify downloads and unpack the `.coqi.zst` without a JS crypto or
//! zstd dependency, and without pulling 20-30 MB files through the JS bridge.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// SHA-256 of a file, streamed. Returns (hex, size).
pub fn sha256_file(path: &Path) -> Result<(String, u64), String> {
    let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut h, mut n, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 16]);
    loop {
        let k = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((hex(&h.finalize()), n))
}

/// Decompress a zstd file to `out` (written to `<out>.part`, then renamed). Returns (sha256 hex, size) of the output.
pub fn unzst_file(path: &Path, out: &Path) -> Result<(String, u64), String> {
    let src = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut dec = zstd::Decoder::new(src).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let res = (|| -> Result<(String, u64), String> {
        let mut dst = File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let (mut h, mut n, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 16]);
        loop {
            let k = dec.read(&mut buf).map_err(|e| format!("{}: not valid zstd: {e}", path.display()))?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            dst.write_all(&buf[..k]).map_err(|e| format!("{}: {e}", part.display()))?;
            n += k as u64;
        }
        dst.sync_all().map_err(|e| e.to_string())?;
        Ok((hex(&h.finalize()), n))
    })();
    match res {
        Ok(r) => {
            std::fs::rename(&part, out).map_err(|e| format!("{}: {e}", out.display()))?;
            Ok(r)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Atomic replace of `to` by `from` (same filesystem). The sync layer uses this to swap in a verified download.
pub fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::rename(from, to).map_err(|e| format!("{} -> {}: {e}", from.display(), to.display()))
}

static PAIR: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Held while the dataset + index pair is being swapped or read.
pub(crate) fn lock_pair() -> std::sync::MutexGuard<'static, ()> {
    PAIR.lock().unwrap_or_else(|p| p.into_inner())
}

fn next_of(p: &Path) -> std::path::PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".next");
    s.into()
}

/// Replace a dataset and its index as one unit. Both are first renamed to `<target>.next`, index first; from the moment
/// `<coqd>.next` exists the swap counts as decided, and `finish_commit` (run by every open) completes it after a crash.
pub fn commit_pair(coqd_from: &Path, coqi_from: &Path, coqd: &Path, coqi: &Path) -> Result<(), String> {
    let _pair = lock_pair();
    finish_commit(coqd, coqi)?; // never overwrite half of an unfinished swap
    move_file(coqi_from, &next_of(coqi))?;
    move_file(coqd_from, &next_of(coqd))?;
    finish_commit(coqd, coqi)
}

/// Complete a decided swap. A lone `<coqi>.next` (crash before the swap was decided) is ignored. Caller holds `lock_pair`.
pub(crate) fn finish_commit(coqd: &Path, coqi: &Path) -> Result<(), String> {
    let (next_d, next_i) = (next_of(coqd), next_of(coqi));
    if next_d.exists() {
        if next_i.exists() {
            move_file(&next_i, coqi)?;
        }
        move_file(&next_d, coqd)?;
    }
    Ok(())
}

/// Apply a `.coqp` to the dataset at `path`, writing the result to `out` (via `<out>.part`, then renamed). Needs no open engine,
/// so overlays (prices) can be patched without loading the card data. Returns (sha256 hex, size) of the output.
pub fn patch_file(path: &Path, patch: &Path, out: &Path) -> Result<(String, u64), String> {
    patch_file_stats(path, patch, out).map(|(h, n, _)| (h, n))
}

/// `patch_file` plus diagnostics for the JS side (0.0.9-1): `{ms, reused, encoded}` = wall time and how many row blocks were copied
/// from the old file vs recompressed (a daily patch should reuse most of them).
pub fn patch_file_stats(path: &Path, patch: &Path, out: &Path) -> Result<(String, u64, Value), String> {
    let t0 = std::time::Instant::now();
    coqc_format::coqd::block_counts_reset();
    let old = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let p = std::fs::read(patch).map_err(|e| format!("{}: {e}", patch.display()))?;
    let new = coqc_format::patch::apply_patch(&old, &p)?;
    drop(old); // peak memory: the patch step holds old + new + its own working copies at once
    drop(p);
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    std::fs::write(&part, &new).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, out).map_err(|e| format!("{}: {e}", out.display()))?;
    let (reused, encoded) = coqc_format::coqd::block_counts();
    Ok((hex(&Sha256::digest(&new)), new.len() as u64, json!({"ms": t0.elapsed().as_millis() as u64, "reused": reused, "encoded": encoded})))
}

/// Apply a `.coqid` index delta to the `.coqi` at `path`, writing the result to `out` (via `<out>.part`, then renamed). Needs no open
/// engine (0.0.8-3): the sync uses it so the next open finds an index that matches the patched dataset . Fails unless the delta's base hash is `path`'s hash and its result hash verifies. Returns (sha256 hex, size).
pub fn patch_index_file(path: &Path, delta: &Path, out: &Path) -> Result<(String, u64), String> {
    let old = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let d = std::fs::read(delta).map_err(|e| format!("{}: {e}", delta.display()))?;
    let new = coqc_format::coqi::apply_delta(&old, &d).map_err(|e| format!("index delta: {e:?}"))?;
    drop(old);
    drop(d);
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    std::fs::write(&part, &new).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok((hex(&Sha256::digest(&new)), new.len() as u64))
}

/// `sha256File {path}`, `unzstFile {path, out}`, `patchFile {path, patch, out}`, `patchIndexFile {path, delta, out}`, `moveFile {from, to}` (atomic replace), `commitPair {coqdFrom, coqiFrom, coqd, coqi}`, `removeFile {path}` (missing is fine); `None` when `method` is not a file helper.
pub fn call(method: &str, a: &Value) -> Option<Result<Value, String>> {
    let s = |k: &str| a.get(k).and_then(Value::as_str).ok_or(format!("missing {k}"));
    match method {
        "sha256File" => Some(s("path").and_then(|p| sha256_file(Path::new(p))).map(|(h, n)| json!({"sha256": h, "size": n}))),
        "unzstFile" => Some(
            s("path").and_then(|p| s("out").and_then(|o| unzst_file(Path::new(p), Path::new(o)))).map(|(h, n)| json!({"sha256": h, "size": n})),
        ),
        "patchFile" => Some(
            s("path")
                .and_then(|p| s("patch").and_then(|q| s("out").and_then(|o| patch_file_stats(Path::new(p), Path::new(q), Path::new(o)))))
                .map(|(h, n, st)| json!({"sha256": h, "size": n, "ms": st["ms"], "reused": st["reused"], "encoded": st["encoded"]})),
        ),
        "patchIndexFile" => Some(
            s("path")
                .and_then(|p| s("delta").and_then(|q| s("out").and_then(|o| patch_index_file(Path::new(p), Path::new(q), Path::new(o)))))
                .map(|(h, n)| json!({"sha256": h, "size": n})),
        ),
        "moveFile" => Some(s("from").and_then(|f| s("to").and_then(|t| move_file(Path::new(f), Path::new(t)))).map(|_| Value::Null)),
        "commitPair" => Some(
            s("coqdFrom")
                .and_then(|a| s("coqiFrom").and_then(|b| s("coqd").and_then(|c| s("coqi").and_then(|d| commit_pair(Path::new(a), Path::new(b), Path::new(c), Path::new(d))))))
                .map(|_| Value::Null),
        ),
        "removeFile" => Some(s("path").and_then(|p| match std::fs::remove_file(p) {
            Ok(()) => Ok(Value::Null),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
            Err(e) => Err(format!("{p}: {e}")),
        })),
        _ => None,
    }
}
