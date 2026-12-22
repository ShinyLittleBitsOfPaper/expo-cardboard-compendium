//! `cargo run --release -p coqc-engine --example peek_bench -- cards.coqd [n=60] [prices.coqd]`: time `peek` of n evenly spread ids
//! against a full open, and check both give the same records.
use coqc_format::coqd;
use coqe::{peek::peek, Engine};
use serde_json::{json, Value};
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = std::path::PathBuf::from(args.next().expect("cards.coqd"));
    let n: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(60);
    let bytes = std::fs::read(&path).unwrap();
    let file = coqd::parse(&bytes).unwrap();
    let keys = file.keys(file.schema().unwrap().table("printing").unwrap() as u32).unwrap();
    let count = (keys.len() - 4) / 20;
    let ids: Vec<String> = (0..n)
        .map(|i| keys[4 + i * count / n * 20..][..16].iter().map(|b| format!("{b:02x}")).collect::<String>())
        .map(|h| format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
        .collect();
    let t = Instant::now();
    let got = peek(&path, &ids).unwrap();
    println!("peek {n} of {count}: {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    let mut e = Engine::open(&path, None).unwrap();
    println!("full open: {} ms ({})", t.elapsed().as_millis(), e.info()["openPhases"]);
    assert_eq!(Value::Array(got), e.call("getByKeys", &json!({"ids": ids})).unwrap());
    println!("records match");
    // optional third argument: a prices overlay, to time its attach
    if let Some(p) = args.next() {
        let t = Instant::now();
        e.attach_overlay("prices", std::path::Path::new(&p)).unwrap();
        println!("prices overlay attach: {} ms", t.elapsed().as_millis());
    }
}
