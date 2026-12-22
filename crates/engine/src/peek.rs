//! Records for a few keys without opening the dataset (docs/lazy-open-design.md). Only the row blocks those records need are
//! decoded; the result is what `getByKeys` on an open [`crate::Engine`] would return. Independent of any `Engine` and its lock.
use crate::dialect_for;
use coqc_format::coqd::{self, read_rows};
use coqc_format::schema::Rel;
use coqc_format::table::{ColData, Store};
use serde_json::Value;
use std::path::Path;

/// One record per key, in order; null for an unknown or removed key. Any error means "use the full open instead".
pub fn peek(coqd_path: &Path, keys: &[String]) -> Result<Vec<Value>, String> {
    let fail = |e: coqc_format::codec::Error| format!("{}: {e}", coqd_path.display());
    let bytes = std::fs::read(coqd_path).map_err(|e| format!("{}: {e}", coqd_path.display()))?;
    let file = coqd::parse(&bytes).map_err(fail)?;
    let schema = file.schema().map_err(fail)?;
    schema.validate().map_err(|_| "peek: invalid schema")?;
    let meta = file.meta().map_err(fail)?;
    let dialect = dialect_for(&schema.id);

    let primary = schema.tables.iter().position(|t| matches!(t.rel, Rel::Parent(_))).unwrap_or(0);
    let parent = match &schema.tables[primary].rel {
        Rel::Parent(p) => schema.table(p),
        _ => None,
    };

    // The file's key section: u32 count, then (key[16], row u32) sorted by key, then row. Tombstoned rows are included.
    let sec = file.keys(primary as u32).map_err(fail)?;
    let n = sec.len().saturating_sub(4) / 20;
    let entry = |i: usize| &sec[4 + i * 20..24 + i * 20];
    let lower = |k: &[u8]| {
        let (mut lo, mut hi) = (0, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if &entry(mid)[..16] < k { lo = mid + 1 } else { hi = mid }
        }
        lo
    };
    let found: Vec<Vec<u32>> = keys
        .iter()
        .map(|key| {
            let Some(k) = dialect.parse_key(key).filter(|k| k.len() == 16) else { return vec![] };
            (lower(&k)..n).map(entry).take_while(|e| e[..16] == k[..]).map(|e| u32::from_le_bytes([e[16], e[17], e[18], e[19]])).collect()
        })
        .collect();

    let mut small = Store::new(schema.clone());
    (small.epoch, small.source_date, small.dicts, small.props) = (meta.epoch, meta.source_date, meta.dicts, meta.props);

    // Copy `rows` of table `ti` and of its sidecars into `small`; row i of each is `rows[i]`.
    let load = |small: &mut Store, ti: usize, rows: &[u32]| -> Result<(), String> {
        let name = &schema.tables[ti].name;
        for (i, def) in schema.tables.iter().enumerate() {
            if i != ti && !matches!(&def.rel, Rel::Sidecar(p) if p == name) {
                continue;
            }
            let (t, at) = read_rows(def, file.rows(i as u32).map_err(fail)?, meta.counts[i] as usize, rows).map_err(fail)?;
            for j in at {
                let end = small.tables[i].rows();
                small.tables[i].set_row_from(end, &t, j);
            }
        }
        Ok(())
    };

    let mut rows: Vec<u32> = found.iter().flatten().copied().collect();
    rows.sort_unstable();
    rows.dedup();
    load(&mut small, primary, &rows)?;

    // Follow the refs into the parent table, then renumber them to the small store's rows.
    for (ci, col) in schema.tables[primary].columns.iter().enumerate() {
        if !matches!(col.ty, coqc_format::schema::ColType::Ref(_)) {
            continue;
        }
        let Some(parent) = parent else { return Err("peek: ref without a parent table".into()) };
        if !matches!(&col.ty, coqc_format::schema::ColType::Ref(n) if *n == schema.tables[parent].name) || small.tables[parent].rows() > 0 {
            return Err("peek: unsupported refs".into());
        }
        let ColData::Ref(refs) = &small.tables[primary].cols[ci] else { return Err("peek: bad ref column".into()) };
        let live: Vec<u32> = refs.iter().zip(&small.tables[primary].tomb).filter(|(_, dead)| !**dead).map(|(r, _)| *r).collect();
        let mut wanted = live;
        wanted.sort_unstable();
        wanted.dedup();
        load(&mut small, parent, &wanted)?;
        if let ColData::Ref(refs) = &mut small.tables[primary].cols[ci] {
            refs.iter_mut().for_each(|r| *r = wanted.binary_search(r).unwrap_or(0) as u32);
        }
    }

    Ok(found
        .iter()
        .map(|cands| {
            // Like the dialect's key map: live rows only, the highest one wins.
            cands
                .iter()
                .rev()
                .filter_map(|r| rows.binary_search(r).ok())
                .find(|&i| !small.tables[primary].tomb[i])
                .map_or(Value::Null, |i| dialect.record_json(&small, i as u32))
        })
        .collect())
}
