use crate::schema::MasterDocument;
use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Serialize)]
struct ReviewRow<'a> {
    k: &'a str,
    kind: &'a str,
    cat: &'a str,
    st: &'a str,
    src: &'a str,
    tgt: &'a str,
}

/// Generates a standalone offline HTML review page paginated at `page_size` rows/page (default 100).
pub fn run_export_review(
    master_path: &Path,
    out_html: &Path,
    page_size: usize,
) -> Result<usize, String> {
    if !master_path.is_file() {
        return Err(format!("Master file not found: {}", master_path.display()));
    }
    let raw = fs::read_to_string(master_path)
        .map_err(|e| format!("Read master {}: {e}", master_path.display()))?;
    let doc: MasterDocument = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Parse master {}: {e}", master_path.display()))?;

    let rows: Vec<ReviewRow<'_>> = doc
        .entries
        .iter()
        .map(|(k, e)| ReviewRow {
            k: k.as_str(),
            kind: e.kind.as_str(),
            cat: e.category.as_str(),
            st: e.status.as_deref().unwrap_or(""),
            src: e.source.as_str(),
            tgt: e.target.as_str(),
        })
        .collect();
    let count = rows.len();
    let json_data = serde_json::to_string(&rows)
        .map_err(|e| format!("Serialize review rows: {e}"))?
        .replace("</", "<\\/");

    let eff_page = page_size.max(1);
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Imugi Translation Review ({count} entries)</title>
<style>
:root{{--bg:#12141a;--panel:#1b1f29;--line:#2d3444;--fg:#e6ebf5;--muted:#9aa5ba;--accent:#5ca8ff;}}
*{{box-sizing:border-box}}body{{margin:0;background:var(--bg);color:var(--fg);font:14px/1.45 system-ui,sans-serif}}
header{{position:sticky;top:0;background:var(--panel);border-bottom:1px solid var(--line);padding:10px 14px;display:flex;gap:8px;flex-wrap:wrap;align-items:center}}
input,select,button{{background:#101319;color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:6px 10px;font:inherit}}
button{{cursor:pointer}}button:hover{{border-color:var(--accent)}}
.meta{{margin-left:auto;color:var(--muted);font-size:12px}}
table{{width:100%;border-collapse:collapse;table-layout:fixed}}
th,td{{border-bottom:1px solid var(--line);padding:8px 10px;vertical-align:top;word-break:break-word}}
th{{text-align:left;background:#161a22;color:var(--muted);font-weight:600}}
.k{{font-family:monospace;font-size:12px;color:var(--muted)}}
.zwsp{{background:#663c00;color:#ffd27d;border-radius:3px;padding:0 2px;font-size:11px}}
.pager{{display:flex;gap:8px;align-items:center;padding:12px 14px;background:var(--panel);border-top:1px solid var(--line)}}
</style>
</head>
<body>
<header>
  <strong>Imugi Review</strong>
  <input id="q" placeholder="Filter key / source / target..." style="min-width:260px">
  <select id="kind"><option value="">All kinds</option><option>gameplay</option><option>static_ui</option><option>startup</option></select>
  <select id="st"><option value="">All statuses</option><option>machine</option><option>reviewed</option><option>locked</option><option>untranslated</option></select>
  <span class="meta" id="meta"></span>
</header>
<table>
  <thead><tr><th style="width:18%">Key / Kind</th><th style="width:41%">Source</th><th style="width:41%">Target</th></tr></thead>
  <tbody id="tb"></tbody>
</table>
<div class="pager">
  <button id="prev">Prev</button>
  <span id="pg"></span>
  <button id="next">Next</button>
</div>
<script>
const ROWS = {json_data};
const PAGE_SIZE = {eff_page};
let filtered = ROWS, page = 0;
const esc = s => s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/\u200B/g,'<span class="zwsp">ZWSP</span>').replace(/\n/g,'<br>');
function applyFilter(){{
  const q = document.getElementById('q').value.trim().toLowerCase();
  const k = document.getElementById('kind').value;
  const st = document.getElementById('st').value;
  filtered = ROWS.filter(r => (!k || r.kind===k) && (!st || r.st===st) && (!q || r.k.toLowerCase().includes(q) || r.src.toLowerCase().includes(q) || r.tgt.toLowerCase().includes(q)));
  page = 0; render();
}}
function render(){{
  const totalPages = Math.max(1, Math.ceil(filtered.length / PAGE_SIZE));
  page = Math.max(0, Math.min(page, totalPages - 1));
  const slice = filtered.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
  document.getElementById('tb').innerHTML = slice.map(r =>
    `<tr><td class="k">${{esc(r.k)}}<br>${{esc(r.kind)}} ${{r.st ? '· '+esc(r.st) : ''}}</td><td>${{esc(r.src)}}</td><td>${{esc(r.tgt)}}</td></tr>`
  ).join('');
  document.getElementById('meta').textContent = `${{filtered.length}} / ${{ROWS.length}} entries`;
  document.getElementById('pg').textContent = `Page ${{page + 1}} / ${{totalPages}} (${{PAGE_SIZE}}/page)`;
}}
document.getElementById('q').addEventListener('input', applyFilter);
document.getElementById('kind').addEventListener('change', applyFilter);
document.getElementById('st').addEventListener('change', applyFilter);
document.getElementById('prev').onclick = () => {{ page--; render(); window.scrollTo(0,0); }};
document.getElementById('next').onclick = () => {{ page++; render(); window.scrollTo(0,0); }};
render();
</script>
</body>
</html>
"#
    );

    crate::schema::write_bytes_atomic(out_html, html.as_bytes())?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{MasterEntry, MASTER_FORMAT_V2};
    use std::collections::BTreeMap;

    #[test]
    fn exports_paginated_standalone_review_html() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_review_test_{ns}"));
        fs::create_dir_all(&dir).unwrap();
        let mp = dir.join("translation_master.json");
        let hp = dir.join("review.html");
        let mut entries = BTreeMap::new();
        entries.insert("static_ui:ok".into(), MasterEntry {
            kind: "static_ui".into(),
            source: "決定".into(),
            target: "</script>ตกลง".into(),
            status: Some("machine".into()),
            ..Default::default()
        });
        crate::schema::write_json_atomic(&mp, &MasterDocument { format: MASTER_FORMAT_V2.into(), custom_dictionary: Vec::new(), entries }).unwrap();
        let n = run_export_review(&mp, &hp, 100).unwrap();
        assert_eq!(n, 1);
        let html = fs::read_to_string(&hp).unwrap();
        assert!(html.contains("const PAGE_SIZE = 100;"));
        assert!(!html.contains("</script>ตกลง"));
        assert!(html.contains("<\\/script>ตกลง"));
        let _ = fs::remove_dir_all(&dir);
    }
}
