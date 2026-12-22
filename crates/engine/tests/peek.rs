//! `peek` must return exactly what `getByKeys` on the open engine returns.
use coqc::{compile, Options};
use coqc_mtg::synth;
use coqc_mtg::write;
use coqe::{peek::peek, Engine};
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("coqe-peek-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn matches_the_open_engine_across_blocks() {
    let dir = tmp("synth");
    let src = dir.join("cards.jsonl");
    synth::generate(&src, 2000, 0).unwrap();
    let (mut ds, _) = compile(&src, None, &Options { source_date: 20260701, ..Default::default() }).unwrap();
    assert!(ds.printings.len() > 1024, "needs several blocks");
    // one removed row: its key must give null
    let gone = 300;
    let gone_id = ds.printings[gone].scryfall_id;
    ds.printings[gone] = coqc_mtg::PrintingRecord::tombstone(gone_id);
    let coqd = dir.join("c.coqd");
    std::fs::write(&coqd, write(&ds).unwrap().0).unwrap();

    let hyphen = |b: &[u8; 16]| {
        let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
        format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    };
    let last = ds.printings.len() - 1;
    let mut ids: Vec<String> = [last, 0, 255, 256, gone, 777, 0].iter().map(|&i| hyphen(&ds.printings[i].scryfall_id)).collect();
    ids.extend(["00000000-0000-0000-0000-000000000000".into(), "nope".into()]);

    let mut e = Engine::open(&coqd, None).unwrap();
    let want = e.call("getByKeys", &json!({"ids": ids})).unwrap();
    let got = peek(&coqd, &ids).unwrap();
    assert_eq!(Value::Array(got.clone()), want);
    assert!(got[0].is_object() && got[4].is_null() && got[7].is_null() && got[8].is_null());
    assert_eq!(peek(&coqd, &[]).unwrap(), Vec::<Value>::new());

    // the same through the C ABI's dispatcher, which needs no open engine
    let reply = coqe::ffi::call_json("peek", &json!({"coqd": coqd.to_str().unwrap(), "ids": ids}).to_string());
    assert_eq!(serde_json::from_str::<Value>(&reply).unwrap()["ok"], Value::Array(got.clone()));
}

#[test]
fn missing_or_broken_file_is_an_error() {
    let dir = tmp("bad");
    assert!(peek(&dir.join("none.coqd"), &[]).is_err());
    std::fs::write(dir.join("bad.coqd"), b"COQDxx").unwrap();
    assert!(peek(&dir.join("bad.coqd"), &[]).is_err());
}
