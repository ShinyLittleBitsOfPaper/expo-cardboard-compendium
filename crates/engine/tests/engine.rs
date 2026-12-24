use coqc::{compile, Options};
use coqc_format::coqi;
use coqc_mtg::write;
use coqe::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;

fn fx(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../compiler/tests/fixtures").join(n)
}

fn opts() -> Options {
    Options { source_date: 20260701, ..Default::default() }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("coqe-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn open_search_cards_scope_and_ffi() {
    let dir = tmp("a");
    let (a, _) = compile(&fx("sample_a.jsonl"), None, &opts()).unwrap();
    let (bytes, _) = write(&a).unwrap();
    let (coqd, coqi_p) = (dir.join("c.coqd"), dir.join("c.coqi"));
    std::fs::write(&coqd, &bytes).unwrap();

    // a missing or foreign index is refused, never built
    assert!(Engine::open(&coqd, Some(&coqi_p)).err().unwrap().contains("search index unusable"));
    assert!(!coqi_p.exists());
    let mut other = coqc::build_index_file(&bytes).unwrap();
    other[6..38].copy_from_slice(&[1u8; 32]);
    std::fs::write(&coqi_p, other).unwrap();
    assert!(Engine::open(&coqd, Some(&coqi_p)).err().unwrap().contains("another dataset"));
    assert_eq!(Engine::open(&coqd, None).unwrap().info()["index"], "built");
    coqe::write_index(&coqd, &coqi_p).unwrap();
    let mut e = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    assert_eq!(e.info()["index"], "coqi");

    let r = e.call("search", &json!({"query": "bolt", "cards": true, "limit": 5})).unwrap();
    let n = r["total"].as_u64().unwrap();
    assert!(n >= 1);
    let first = &r["cards"][0];
    assert_eq!(first["name"], "Lightning Bolt");
    let id = first["id"].as_str().unwrap().to_string();
    assert_eq!(e.call("getByScryfallId", &json!({"id": id})).unwrap()["name"], "Lightning Bolt");
    assert_eq!(e.call("getByScryfallId", &json!({"id": "00000000-0000-0000-0000-000000000000"})).unwrap(), Value::Null);
    assert_eq!(e.call("getCards", &json!({"rows": r["rows"]})).unwrap()[0]["id"], first["id"]);

    // scope: only registered printings can match; unknown ids are counted, unknown sets rejected
    let s = e.call("registerScope", &json!({"name": "mine", "ids": [id, id, "nope"]})).unwrap();
    assert_eq!((s["resolved"].as_u64(), s["unknown"].as_u64()), (Some(1), Some(1)));
    let all = e.call("search", &json!({"query": "t:instant"})).unwrap()["total"].as_u64().unwrap();
    let scoped = e.call("search", &json!({"query": "t:instant", "scope": "mine"})).unwrap();
    assert_eq!(scoped["total"], 1);
    let keyed = e.call("search", &json!({"query": "t:instant", "scope": "mine", "keys": true})).unwrap();
    assert_eq!(keyed["keys"], json!([id]));
    assert!(scoped.get("keys").is_none());
    assert!(e.call("registerSet", &json!({"name": "old", "ids": [id]})).is_ok());
    e.call("dropSet", &json!({"name": "old"})).unwrap();
    assert!(all > 1);
    assert!(e.call("search", &json!({"query": "x", "scope": "nope"})).is_err());
    assert!(e.call("search", &json!({"query": "frobnicate:1"})).is_err());

    // C ABI wrapper returns {ok}/{error}
    let ok: Value = serde_json::from_str(&coqe::ffi::call_json("open", &json!({"coqd": coqd, "coqi": coqi_p}).to_string())).unwrap();
    assert!(ok["ok"]["printings"].as_u64().unwrap() > 0);
    let s: Value = serde_json::from_str(&coqe::ffi::call_json("search", r#"{"query":"bolt","limit":1}"#)).unwrap();
    assert_eq!(s["ok"]["rows"].as_array().unwrap().len(), 1);
    let bad: Value = serde_json::from_str(&coqe::ffi::call_json("search", "{")).unwrap();
    assert!(bad["error"].is_string());
    coqe::ffi::call_json("close", "");
    let closed: Value = serde_json::from_str(&coqe::ffi::call_json("info", "")).unwrap();
    assert_eq!(closed["error"], "engine not open");
}

#[test]
fn patch_then_index_delta_matches_fresh_build() {
    let dir = tmp("b");
    let (a, _) = compile(&fx("sample_a.jsonl"), None, &opts()).unwrap();
    let (b, _) = compile(&fx("sample_b.jsonl"), Some(&a), &opts()).unwrap();
    let ((ab, _), (bb, _)) = (write(&a).unwrap(), write(&b).unwrap());
    let (coqd, coqi_p) = (dir.join("c.coqd"), dir.join("c.coqi"));
    std::fs::write(&coqd, &ab).unwrap();
    coqe::write_index(&coqd, &coqi_p).unwrap();
    let mut e = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    let before = e.call("search", &json!({"query": "include:extras"})).unwrap()["total"].as_u64().unwrap();

    let (patch, _) = coqc::patch::make_patch(&ab, &bb).unwrap();
    let pp = dir.join("p.coqp");
    std::fs::write(&pp, patch).unwrap();
    let fa = coqc::build_index_file(&ab).unwrap();
    let fb = coqc::build_index_file(&bb).unwrap();
    let (delta, _) = coqi::make_delta(&fa, &fb).unwrap();
    let dp = dir.join("d.coqid");
    std::fs::write(&dp, delta).unwrap();

    // index delta before the dataset patch is refused
    assert!(e.call("applyIndexDelta", &json!({"path": dp})).is_err());
    assert_eq!(e.call("applyPatch", &json!({"path": pp})).unwrap()["index"], "stale");
    assert_eq!(std::fs::read(&coqd).unwrap(), bb, "dataset replays byte-identically");
    assert_eq!(e.call("applyIndexDelta", &json!({"path": dp})).unwrap()["index"], "delta");
    assert_eq!(std::fs::read(&coqi_p).unwrap(), fb, "index replays byte-identically");
    let after = e.call("search", &json!({"query": "include:extras"})).unwrap()["total"].as_u64().unwrap();
    assert!(after > before);

    // skipping the delta: searches fail instead of rebuilding
    std::fs::write(&coqd, &ab).unwrap();
    std::fs::write(&coqi_p, &fa).unwrap();
    let mut e = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    e.call("applyPatch", &json!({"path": pp})).unwrap();
    assert!(e.call("search", &json!({"query": "include:extras"})).unwrap_err().contains("search index unusable"));
}

#[test]
fn interrupted_pair_swap_is_finished_by_open() {
    let dir = tmp("swap");
    std::fs::create_dir_all(&dir).unwrap();
    let (a, _) = compile(&fx("sample_a.jsonl"), None, &opts()).unwrap();
    let (b, _) = compile(&fx("sample_b.jsonl"), Some(&a), &opts()).unwrap();
    let ((ab, _), (bb, _)) = (write(&a).unwrap(), write(&b).unwrap());
    let (fa, fb) = (coqc::build_index_file(&ab).unwrap(), coqc::build_index_file(&bb).unwrap());
    let (coqd, coqi_p) = (dir.join("c.coqd"), dir.join("c.coqi"));
    let (next_d, next_i) = (dir.join("c.coqd.next"), dir.join("c.coqi.next"));
    let put = |p: &std::path::Path, b: &[u8]| std::fs::write(p, b).unwrap();
    let open = || Engine::open(&coqd, Some(&coqi_p)).unwrap();
    // only the index staged: not decided, old pair stays
    put(&coqd, &ab);
    put(&coqi_p, &fa);
    put(&next_i, &fb);
    open();
    assert_eq!(std::fs::read(&coqd).unwrap(), ab);
    // both staged, nothing swapped
    put(&next_d, &bb);
    open();
    assert_eq!((std::fs::read(&coqd).unwrap(), std::fs::read(&coqi_p).unwrap()), (bb.clone(), fb.clone()));
    // index swapped, dataset not
    put(&coqd, &ab);
    put(&next_d, &bb);
    open();
    assert_eq!(std::fs::read(&coqd).unwrap(), bb);
    // the call the sync uses
    put(&dir.join("d.part"), &ab);
    put(&dir.join("i.part"), &fa);
    coqe::files::commit_pair(&dir.join("d.part"), &dir.join("i.part"), &coqd, &coqi_p).unwrap();
    open();
    assert_eq!(std::fs::read(&coqd).unwrap(), ab);
    assert!(!next_d.exists() && !next_i.exists());
}

#[test]
fn file_helpers_hash_and_unzstd() {
    use sha2::{Digest, Sha256};
    let dir = tmp("files");
    std::fs::create_dir_all(&dir).unwrap();
    let raw: Vec<u8> = (0..300_000u32).flat_map(|i| (i % 251).to_le_bytes()).collect();
    let want: String = Sha256::digest(&raw).iter().map(|b| format!("{b:02x}")).collect();
    let (plain, z, out) = (dir.join("a.bin"), dir.join("a.bin.zst"), dir.join("b.bin"));
    std::fs::write(&plain, &raw).unwrap();
    std::fs::write(&z, zstd::encode_all(&raw[..], 3).unwrap()).unwrap();
    // through the JSON ABI, with no engine open
    let r: serde_json::Value = serde_json::from_str(&coqe::ffi::call_json("sha256File", &format!(r#"{{"path":{:?}}}"#, plain))).unwrap();
    assert_eq!((r["ok"]["sha256"].as_str().unwrap(), r["ok"]["size"].as_u64().unwrap()), (want.as_str(), raw.len() as u64));
    let r: serde_json::Value =
        serde_json::from_str(&coqe::ffi::call_json("unzstFile", &format!(r#"{{"path":{:?},"out":{:?}}}"#, z, out))).unwrap();
    assert_eq!(r["ok"]["sha256"].as_str().unwrap(), want);
    assert_eq!(std::fs::read(&out).unwrap(), raw);
    assert!(!dir.join("b.bin.part").exists());
    // garbage in: an error, no output file, no leftover .part
    let bad = dir.join("bad.zst");
    std::fs::write(&bad, b"not zstd at all").unwrap();
    let out2 = dir.join("c.bin");
    let r: serde_json::Value =
        serde_json::from_str(&coqe::ffi::call_json("unzstFile", &format!(r#"{{"path":{:?},"out":{:?}}}"#, bad, out2))).unwrap();
    assert!(r["error"].is_string() && !out2.exists() && !dir.join("c.bin.part").exists());
    let r: serde_json::Value = serde_json::from_str(&coqe::ffi::call_json("sha256File", r#"{"path":"/nonexistent/x"}"#)).unwrap();
    assert!(r["error"].is_string());
    // moveFile replaces an existing target; removeFile of a missing file is not an error
    let (a, b) = (dir.join("m1"), dir.join("m2"));
    std::fs::write(&a, b"new").unwrap();
    std::fs::write(&b, b"old").unwrap();
    let r: serde_json::Value = serde_json::from_str(&coqe::ffi::call_json("moveFile", &format!(r#"{{"from":{:?},"to":{:?}}}"#, a, b))).unwrap();
    assert!(r["ok"].is_null() && std::fs::read(&b).unwrap() == b"new" && !a.exists());
    for _ in 0..2 {
        let r: serde_json::Value = serde_json::from_str(&coqe::ffi::call_json("removeFile", &format!(r#"{{"path":{:?}}}"#, b))).unwrap();
        assert!(r["ok"].is_null());
    }
}

#[test]
fn price_overlay_attach_search_and_patch_file() {
    use coqc_mtg::prices::PriceTable;
    let dir = tmp("p");
    let (a, _) = compile(&fx("sample_a.jsonl"), None, &opts()).unwrap();
    let (bytes, _) = write(&a).unwrap();
    let (coqd, coqi_p, pr) = (dir.join("c.coqd"), dir.join("c.coqi"), dir.join("prices.coqd"));
    std::fs::write(&coqd, &bytes).unwrap();
    let st = coqc_format::coqd::read_store(&bytes).unwrap();
    let rows = st.table("printing").unwrap().1.rows();
    let mk = |bump: u32| {
        let mut t = PriceTable::new(st.epoch, 20261101, rows);
        for i in 0..rows {
            if i % 2 == 0 {
                t.cols[0][i] = 1 + 50 + (i as u32) * 100 + bump; // tcg_normal cents + 1 (0 = no price)
            }
            if i % 3 == 0 {
                t.cols[3][i] = 1 + 80; // cm_normal EUR 0.80
            }
        }
        t
    };
    let (p1, p2) = (mk(0), mk(500));
    let (b1, b2) = (p1.encode().unwrap(), p2.encode().unwrap());
    std::fs::write(&pr, &b1).unwrap();

    coqe::write_index(&coqd, &coqi_p).unwrap();
    let mut e = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    // without the overlay a price query says so instead of matching nothing
    assert!(e.call("search", &json!({"query": "usd>1"})).unwrap_err().contains("prices overlay"));
    let a = e.call("attachOverlay", &json!({"id": "prices", "path": pr})).unwrap();
    assert_eq!(a["overlays"]["prices"]["rows"], rows);
    let count = |t: &PriceTable, col: usize, f: &dyn Fn(u32) -> bool| (0..rows).filter(|&i| t.cents(i, col).is_some_and(f)).count() as u64;
    let q = |e: &mut Engine, s: &str| e.call("search", &json!({"query": format!("{s} include:extras")})).unwrap()["total"].as_u64().unwrap();
    assert_eq!(q(&mut e, "usd>1"), count(&p1, 0, &|c| c > 100));
    assert_eq!(q(&mut e, "usd<=0.5"), count(&p1, 0, &|c| c <= 50));
    assert_eq!(q(&mut e, "eur=0.8"), count(&p1, 3, &|c| c == 80));
    assert_eq!(q(&mut e, "usdfoil>0"), 0, "no foil prices at all");
    assert_eq!(q(&mut e, "usd>1 usd<=0.5"), 0);

    // patch the overlay file without an engine, re-attach: new prices, byte-identical to a fresh encode
    let (patch, _) = coqc::patch::make_patch(&b1, &b2).unwrap();
    let pp = dir.join("p.coqp");
    std::fs::write(&pp, patch).unwrap();
    let out = dir.join("prices.next");
    let r = coqe::files::call("patchFile", &json!({"path": pr, "patch": pp, "out": out})).unwrap().unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b2);
    assert_eq!(r["size"], b2.len());
    std::fs::rename(&out, &pr).unwrap();
    e.call("attachOverlay", &json!({"id": "prices", "path": pr})).unwrap();
    assert_eq!(q(&mut e, "usd>1"), count(&p2, 0, &|c| c > 100));

    // MTGJSON prices come back Scryfall-shaped, from the overlay only (compiled card data never carries Scryfall prices)
    let gp = e.call("getPrices", &json!({"rows": [0, 1, 99999]})).unwrap();
    let want0 = p2.cents(0, 0).unwrap();
    assert_eq!(gp[0]["usd"], format!("{}.{:02}", want0 / 100, want0 % 100));
    assert_eq!(gp[0]["eur"], "0.80");
    assert!(gp[0]["usd_foil"].is_null() && gp[1]["usd"].is_null() && gp[2].is_null());
    let with = e.call("getRecords", &json!({"rows": [0], "prices": true})).unwrap();
    assert_eq!(with[0]["prices"]["usd"], gp[0]["usd"]);
    assert!(e.call("getRecords", &json!({"rows": [0]})).unwrap()[0].get("prices").is_none());
    let s = e.call("search", &json!({"query": "include:extras", "limit": 2, "cards": true, "prices": true})).unwrap();
    assert!(s["cards"][0]["prices"].is_object());

    // an overlay of another epoch is refused; detaching restores the error
    let mut other = mk(0);
    other.cards_epoch += 1;
    std::fs::write(dir.join("o.coqd"), other.encode().unwrap()).unwrap();
    assert!(e.call("attachOverlay", &json!({"id": "x", "path": dir.join("o.coqd")})).unwrap_err().contains("epoch"));
    e.call("detachOverlay", &json!({"id": "prices"})).unwrap();
    assert!(e.call("search", &json!({"query": "usd>1"})).is_err());
    // generic aliases
    assert!(e.call("getRecords", &json!({"rows": [0]})).unwrap()[0].is_object());
}

#[test]
fn batch_lookups_and_persistent_sets() {
    let dir = tmp("s");
    let (a, _) = compile(&fx("sample_a.jsonl"), None, &opts()).unwrap();
    let (bytes, _) = write(&a).unwrap();
    let (coqd, coqi_p, sp) = (dir.join("c.coqd"), dir.join("c.coqi"), dir.join("sets.json"));
    std::fs::write(&coqd, &bytes).unwrap();
    coqe::write_index(&coqd, &coqi_p).unwrap();
    let mut e = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    let cards = e.call("search", &json!({"query": "include:extras", "limit": 3, "cards": true})).unwrap();
    let ids: Vec<String> = cards["cards"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
    let mut q = ids.clone();
    q.insert(1, "nope".into());
    let rows = e.call("rowsOf", &json!({"ids": q})).unwrap();
    assert_eq!(rows[0], cards["rows"][0]);
    assert!(rows[1].is_null());
    assert_eq!(rows[2], cards["rows"][1]);
    let recs = e.call("getByKeys", &json!({"ids": q})).unwrap();
    assert_eq!(recs[0]["id"], ids[0]);
    assert!(recs[1].is_null());
    assert_eq!(e.call("getByScryfallIds", &json!({"ids": q})).unwrap(), recs);

    // rowsByText (0.0.15-2): set + collector number of known cards, folded (case-insensitive), unknown key -> empty, duplicate key repeated
    let c0 = &cards["cards"][0];
    let (set0, cn0) = (c0["set"].as_str().unwrap().to_uppercase(), c0["collector_number"].as_str().unwrap().to_string());
    let hits = e.call("rowsByText", &json!({"fields": ["set_f", "cn_f"], "keys": [[set0, cn0], ["zzzz", "1"], [set0, cn0]]})).unwrap();
    let h0: Vec<u64> = hits[0].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert!(h0.contains(&cards["rows"][0].as_u64().unwrap()));
    assert!(hits[1].as_array().unwrap().is_empty());
    assert_eq!(hits[2], hits[0]);
    assert!(e.call("rowsByText", &json!({"fields": ["set_f", "cn_f"], "keys": [["x"]]})).is_err());
    assert!(e.call("rowsByText", &json!({"fields": [], "keys": []})).is_err());

    // register by rows (out-of-range rows are counted as unknown), search in scope, persist and reload
    let r = e.call("registerRows", &json!({"name": "mine", "rows": [cards["rows"][0], cards["rows"][1], 9999999]})).unwrap();
    assert_eq!((r["resolved"].as_u64(), r["unknown"].as_u64()), (Some(2), Some(1)));
    assert_eq!(e.call("search", &json!({"query": "include:extras", "scope": "mine"})).unwrap()["total"], 2);
    e.call("saveSets", &json!({"path": sp})).unwrap();
    coqe::write_index(&coqd, &coqi_p).unwrap();
    let mut e2 = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    assert!(e2.call("search", &json!({"query": "x", "scope": "mine"})).is_err());
    assert_eq!(e2.call("loadSets", &json!({"path": sp})).unwrap()["loaded"], 1);
    assert_eq!(e2.call("search", &json!({"query": "include:extras", "scope": "mine"})).unwrap()["total"], 2);
    e2.call("dropSet", &json!({"name": "mine"})).unwrap();
    assert!(e2.call("search", &json!({"query": "x", "scope": "mine"})).is_err());
    // another epoch or a broken file loads nothing
    std::fs::write(&sp, br#"{"epoch": 424242, "sets": {"mine": [0]}}"#).unwrap();
    assert_eq!(e2.call("loadSets", &json!({"path": sp})).unwrap()["loaded"], 0);
    std::fs::write(&sp, b"garbage").unwrap();
    assert_eq!(e2.call("loadSets", &json!({"path": sp})).unwrap()["loaded"], 0);
    assert_eq!(e2.call("loadSets", &json!({"path": dir.join("none.json")})).unwrap()["loaded"], 0);
}

#[test]
fn art_hash_match() {
    use coqc::arthash::ArtHashTable;
    let dir = tmp("art");
    let (a, _) = compile(&fx("sample_a.jsonl"), None, &opts()).unwrap();
    let (bytes, _) = write(&a).unwrap();
    let (coqd, coqi_p, ov) = (dir.join("c.coqd"), dir.join("c.coqi"), dir.join("art.coqd"));
    std::fs::write(&coqd, &bytes).unwrap();
    let st = coqc_format::coqd::read_store(&bytes).unwrap();
    let rows = st.table("printing").unwrap().1.rows();
    assert!(rows >= 4);
    // row 0 and 1: art A (identical hash), row 2: art B, row 3: no hash; the rest unhashed
    let (ha, hb) = (0x0f0f_0f0f_0f0f_0f0fu64, 0xffff_0000_ffff_0000u64);
    let mut hashes = vec![None; rows];
    hashes[0] = Some(ha);
    hashes[1] = Some(ha);
    hashes[2] = Some(hb);
    std::fs::write(&ov, ArtHashTable { cards_epoch: st.epoch, date: 20261107, hashes }.encode().unwrap()).unwrap();
    coqe::write_index(&coqd, &coqi_p).unwrap();
    let mut e = Engine::open(&coqd, Some(&coqi_p)).unwrap();
    assert!(e.call("matchArtHash", &json!({"rows": [0], "hashes": ["0000000000000000"]})).unwrap_err().contains("arthash overlay"));
    e.call("attachOverlay", &json!({"id": "arthash", "path": ov})).unwrap();

    // a photo 3 bits away from art A (one of the 9 shifted hashes is what counts)
    let near_a = format!("{:016x}", ha ^ 0b111);
    let far = format!("{:016x}", !ha);
    let m = e.call("matchArtHash", &json!({"rows": [2, 0, 1, 3], "hashes": [far, near_a]})).unwrap();
    let ranked = m["ranked"].as_array().unwrap();
    assert_eq!(ranked.len(), 3);
    assert_eq!(ranked[0]["distance"], 3);
    assert_eq!(ranked[1]["distance"], 3, "printings sharing art tie");
    assert_eq!(ranked[2]["row"], 2);
    assert_eq!(m["unhashed"], json!([3]));
    assert_eq!(m["best"], 3);
    assert_eq!(m["decisive"], true);
    let db = (hb ^ !ha).count_ones().min((hb ^ (ha ^ 0b111)).count_ones());
    assert_eq!(m["margin"], db - 3, "next distinct art minus best");
    assert_eq!(m["confident"], true);
    // only one distinct art among the candidates: nothing to decide
    let one = e.call("matchArtHash", &json!({"rows": [0, 1], "hashes": [format!("{ha:016x}")]})).unwrap();
    assert_eq!((one["decisive"].clone(), one["confident"].clone(), one["best"].clone()), (json!(false), json!(false), json!(0)));
    // too far from everything: not confident whatever the margin
    let bad = e.call("matchArtHash", &json!({"rows": [0, 2], "hashes": [format!("{:016x}", 0x00ff_ff00_00ff_ff00u64)], "maxDistance": 2})).unwrap();
    assert_eq!(bad["confident"], false);
    // nearest art over the whole dataset (0.0.13-4): no rows given, every hashed live row is a candidate
    let n = e.call("nearestArtHash", &json!({"hashes": [near_a.clone()], "maxDistance": 8})).unwrap();
    let nr = n["ranked"].as_array().unwrap();
    assert_eq!(nr.len(), 2, "the two printings sharing art A are within 8 bits, B and the unhashed row are not");
    assert_eq!((nr[0]["distance"].clone(), nr[1]["distance"].clone()), (json!(3), json!(3)));
    assert_eq!(n["best"], 3);
    assert_eq!(n["total"], 2);
    assert_eq!(n["margin"], json!(null), "one distinct art within range");
    let wide = e.call("nearestArtHash", &json!({"hashes": [near_a.clone()], "maxDistance": 64, "limit": 1})).unwrap();
    assert_eq!(wide["ranked"].as_array().unwrap().len(), 1);
    assert_eq!(wide["total"], 3);
    assert_eq!(wide["margin"], json!(db - 3));
    // image hashing: a missing file is an error, malformed hashes too
    assert!(e.call("hashImage", &json!({"path": dir.join("nope.jpg")})).is_err());
    assert!(e.call("matchArtHash", &json!({"rows": [0], "hashes": ["zz"]})).is_err());
}
