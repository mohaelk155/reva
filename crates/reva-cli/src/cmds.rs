//! Comandos de artefactos, trazas, comparación y evidencias.
// `Value[..]` de serde_json no entra en pánico (devuelve Null).
#![allow(clippy::indexing_slicing)]

use crate::{print_json, R};
use reva_artifacts::Report;
use reva_core::evidence::{Evidence, Status};
use reva_engine::Session;
use reva_insight::Outcome;
use serde_json::{json, Value};
use std::path::Path;

fn trim(v: &Value, full: bool) -> Value {
    if full {
        v.clone()
    } else {
        reva_mcp::contract::summarize(v, 50, 400, 0).0
    }
}

fn status_name(s: Status) -> &'static str {
    match s {
        Status::Complete => "completa",
        Status::Partial => "parcial",
        Status::Unknown => "desconocida",
    }
}

fn print_meta(
    summary: &str,
    cov: &reva_core::evidence::Coverage,
    lims: &[reva_core::evidence::Limitation],
    locs: usize,
) {
    outln!("{summary}");
    outln!(
        "cobertura: {}{}",
        status_name(cov.status),
        cov.note
            .as_ref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default()
    );
    if locs > 0 {
        outln!("ubicaciones con evidencia: {locs}");
    }
    for l in lims {
        outln!("  límite [{}]: {}", l.code, l.message);
    }
    outln!();
}

fn print_body(v: &Value, full: bool) -> R<()> {
    let s = serde_json::to_string_pretty(&trim(v, full)).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout().lock();
    use std::io::Write as _;
    match writeln!(out, "{s}") {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
        r => r.map_err(|e| e.to_string()),
    }
}

pub fn show(r: &Report, json: bool, full: bool) -> R<()> {
    if json {
        return print_json(r);
    }
    print_meta(&r.summary, &r.coverage, &r.limitations, r.locations.len());
    print_body(&r.data, full)
}

fn show_outcome(op: &str, summary: &str, o: Outcome, json: bool, full: bool) -> R<()> {
    let ev = Evidence::new(op, o.result)
        .coverage(o.coverage)
        .locations(o.locations)
        .relationships(o.relationships);
    let ev = o
        .limitations
        .into_iter()
        .fold(ev, |e, l| e.limitation(l))
        .finish();
    if json {
        return print_json(&ev);
    }
    print_meta(summary, &ev.coverage, &ev.limitations, ev.locations.len());
    outln!("evidence_id: {}", ev.evidence_id);
    print_body(&ev.normalized_result, full)
}

pub fn inspect(path: &Path, kind: Option<&str>, list: bool, json: bool, full: bool) -> R<()> {
    if list {
        let c = reva_inspect::catalog();
        if json {
            return print_json(&c);
        }
        for k in c["files"].as_array().into_iter().flatten() {
            outln!(
                "{:<22} {}",
                k["id"].as_str().unwrap_or(""),
                k["title"].as_str().unwrap_or("")
            );
        }
        for k in c["directories"].as_array().into_iter().flatten() {
            outln!(
                "{:<22} {} (carpeta)",
                k["id"].as_str().unwrap_or(""),
                k["title"].as_str().unwrap_or("")
            );
        }
        return Ok(());
    }
    let r = reva_inspect::inspect_path(path, kind)?;
    show(&r, json, full)
}

pub fn android(
    path: &Path,
    method: Option<&str>,
    jadx: Option<&Path>,
    json: bool,
    full: bool,
) -> R<()> {
    let i = reva_artifacts::Input::from_path(path)?;
    if let Some(m) = method {
        let dx = reva_android::dex_files(&i.bytes)?;
        let found = reva_android::find_methods(&dx, m, 20);
        if found.is_empty() {
            return Err(format!("método no encontrado: {m}"));
        }
        for f in &found {
            let d = reva_android::method_detail(&dx, f, 100_000);
            if json {
                print_json(&d)?;
                continue;
            }
            outln!("{}  [{}]", f.method, d["dex"].as_str().unwrap_or(""));
            match d["text"].as_str() {
                Some(t) => {
                    for l in t.lines() {
                        outln!("  {l}");
                    }
                }
                None => outln!("  ({})", d["note"].as_str().unwrap_or("")),
            }
            outln!();
        }
        return Ok(());
    }
    let mut r = reva_android::analyze(&i, None)?;
    if let Some(dst) = jadx {
        match reva_android::jadx::decompile(path, dst, std::time::Duration::from_secs(900)) {
            Ok(v) => r.data["jadx"] = v,
            Err(e) => r
                .limitations
                .push(reva_core::evidence::Limitation::new("provider_missing", e)),
        }
    }
    show(&r, json, full)
}

pub fn dotnet(path: &Path, method: Option<&str>, json: bool, full: bool) -> R<()> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(m) = method {
        let img = reva_dotnet::open(&b)?;
        let rows = reva_dotnet::find_methods(&img, m);
        if rows.is_empty() {
            return Err(format!("método no encontrado: {m}"));
        }
        for r in rows {
            let v = reva_dotnet::method_il(&img, r, 100_000)?;
            if json {
                print_json(&v)?;
            } else {
                outln!("{}", v["signature"].as_str().unwrap_or(""));
                for l in v["text"].as_str().unwrap_or("").lines() {
                    outln!("  {l}");
                }
                if let Some(n) = v["note"].as_str() {
                    outln!("  ({n})");
                }
                outln!();
            }
        }
        return Ok(());
    }
    let r = reva_inspect::inspect_path(
        path,
        Some(if reva_dotnet::is_dotnet(&b) {
            "dotnet"
        } else {
            "dotnet_bundle"
        }),
    )?;
    show(&r, json, full)
}

pub fn firmware(path: &Path, extract: Option<&Path>, json: bool, full: bool) -> R<()> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut r = reva_firmware::analyze(&b);
    if let Some(dst) = extract {
        let x = reva_firmware::extract(&b, dst)?;
        let ex: Vec<reva_firmware::Extracted> = x["extracted"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| reva_firmware::Extracted {
                path: v["path"].as_str().unwrap_or("").into(),
                from_offset: v["from_offset"].as_u64().unwrap_or(0) as usize,
                kind: v["kind"].as_str().unwrap_or("").into(),
                size: v["size"].as_u64().unwrap_or(0),
            })
            .collect();
        r.summary = format!(
            "{} — {} ficheros extraídos en {}",
            r.summary,
            ex.len(),
            dst.display()
        );
        r.data["triage"] = json!(reva_firmware::triage_extracted(&ex));
        r.data["extraction"] = x;
    }
    show(&r, json, full)
}

pub fn capture(path: &Path, tshark: bool, json: bool, full: bool) -> R<()> {
    let i = reva_artifacts::Input::from_path(path)?;
    let k = reva_capture::kinds()
        .into_iter()
        .find(|k| (k.sniff)(&i))
        .ok_or(
            "no es una captura reconocida (pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV)",
        )?;
    let mut r = (k.inspect)(&i)?;
    if tshark {
        match reva_capture::tools::tshark_stats(path) {
            Ok(v) => r.data["tshark"] = v,
            Err(e) => r
                .limitations
                .push(reva_core::evidence::Limitation::new("provider_missing", e)),
        }
    }
    show(&r, json, full)
}

pub fn capture_plan(
    target: &str,
    platform: &str,
    seconds: u32,
    focus: &[String],
    json: bool,
) -> R<()> {
    let f: Vec<&str> = focus.iter().map(String::as_str).collect();
    let p = reva_capture::process::plan(target, platform, seconds, &f);
    if json {
        return print_json(&p);
    }
    outln!(
        "Plan de captura de {target} ({platform}, {} s) — no se ejecuta nada",
        p["duration_s"]
    );
    for s in p["safety"].as_array().into_iter().flatten() {
        outln!("  ! {}", s.as_str().unwrap_or(""));
    }
    for (k, s) in p["steps"].as_array().into_iter().flatten().enumerate() {
        outln!("{}. {}", k + 1, s["tool"].as_str().unwrap_or(""));
        outln!("   {}", s["command"].as_str().unwrap_or(""));
        if let Some(t) = s["then"].as_str() {
            outln!("   {t}");
        }
    }
    outln!("Después: reva capture <fichero>");
    Ok(())
}

fn open(p: &Path, arch: Option<&str>) -> R<Session> {
    Session::open_persistent(p, arch, Session::default_db())
}

#[allow(clippy::too_many_arguments)]
pub fn compare(
    a: &Path,
    b: &Path,
    kind: Option<&str>,
    behavior: bool,
    func: Option<&str>,
    arch: Option<&str>,
    json: bool,
    full: bool,
) -> R<()> {
    if behavior || func.is_some() {
        let sa = open(a, arch)?;
        let sb = open(b, arch)?;
        if let Some(f) = func {
            let (fa, fb) = f.split_once(':').unwrap_or((f, f));
            let o = reva_insight::compare::compare_functions(&sa, fa, &sb, fb)?;
            let s = format!("veredicto: {}", o.result["verdict"].as_str().unwrap_or("?"));
            return show_outcome("compare_functions", &s, o, json, full);
        }
        let o = reva_insight::compare::find_changed_behavior(&sa, &sb, 300);
        let s = format!("{} cambios de comportamiento", o.result["total_changes"]);
        return show_outcome("find_changed_behavior", &s, o, json, full);
    }
    let o = reva_insight::compare::compare_artifacts(a, b, kind, 1000)?;
    let s = format!(
        "{} diferencias",
        o.result["differences"].as_array().map_or(0, Vec::len)
    );
    show_outcome("compare_artifacts", &s, o, json, full)
}

#[allow(clippy::too_many_arguments)]
pub fn trace(
    file: &Path,
    arch: Option<&str>,
    mode: &str,
    what: Option<&str>,
    to: Option<&str>,
    depth: usize,
    emulate: bool,
    json: bool,
    full: bool,
) -> R<()> {
    let s = open(file, arch)?;
    fn need<'a>(w: Option<&'a str>, mode: &str) -> R<&'a str> {
        w.ok_or_else(|| format!("el modo {mode} necesita un argumento"))
    }
    let (op, o) =
        match mode {
            "path" => (
                "trace_call_path",
                reva_insight::graph::call_paths(
                    &s,
                    need(what, mode)?,
                    to.ok_or("falta --to")?,
                    depth.max(8),
                    10,
                )?,
            ),
            "build-path" => (
                "build_call_path",
                reva_insight::graph::build_call_path(&s, need(what, mode)?, depth.max(10), 10)?,
            ),
            "feature" => (
                "trace_feature",
                reva_insight::graph::trace_feature(&s, need(what, mode)?, depth, 300)?,
            ),
            "values" => (
                "trace_native_values",
                reva_insight::values::trace_native_values(&s, need(what, mode)?, 30, emulate)?,
            ),
            "ui" => (
                "trace_native_ui_action",
                reva_insight::graph::trace_ui_action(&s, need(what, mode)?, depth)?,
            ),
            "graph" => (
                "get_call_graph",
                reva_insight::graph::call_graph(&s, what, depth, "callees", 2000)?,
            ),
            "unknowns" => (
                "audit_residual_unknowns",
                reva_insight::unknowns::residual_unknowns(&s, &[], 200),
            ),
            m => return Err(format!(
                "modo desconocido: {m} (path, build-path, feature, values, ui, graph, unknowns)"
            )),
        };
    let summary = match mode {
        "path" | "build-path" => {
            format!("{} rutas", o.result["paths"].as_array().map_or(0, Vec::len))
        }
        "feature" => format!(
            "{} semillas, {} funciones",
            o.result["seeds"].as_array().map_or(0, Vec::len),
            o.result["functions"].as_array().map_or(0, Vec::len)
        ),
        "values" => format!(
            "{} sitios de llamada",
            o.result["call_sites"].as_array().map_or(0, Vec::len)
        ),
        "ui" => format!(
            "{} handlers",
            o.result["handlers"].as_array().map_or(0, Vec::len)
        ),
        "graph" => format!(
            "{} nodos, {} aristas",
            o.result["nodes"].as_array().map_or(0, Vec::len),
            o.result["edges"].as_array().map_or(0, Vec::len)
        ),
        _ => format!(
            "{} tipos de desconocido",
            o.result["unknowns"].as_array().map_or(0, Vec::len)
        ),
    };
    // también al ledger persistente
    let ev = Evidence::new(op, o.result.clone())
        .coverage(o.coverage.clone())
        .finish();
    if let Some(db) = &s.db {
        let _ = db.save_evidence(
            &s.key,
            &ev.evidence_id,
            op,
            &serde_json::to_string(&ev).unwrap_or_default(),
        );
    }
    show_outcome(op, &summary, o, json, full)
}

pub fn evidence(file: &Path, arch: Option<&str>, export: Option<&Path>, limit: usize) -> R<()> {
    let s = open(file, arch)?;
    let db = s.db.clone().ok_or_else(|| {
        s.db_error
            .clone()
            .unwrap_or_else(|| "sin base de datos".into())
    })?;
    let rows = db.evidence(&s.key, limit)?;
    if let Some(p) = export {
        let evs: Vec<Value> = rows
            .iter()
            .filter_map(|(_, _, j)| serde_json::from_str(j).ok())
            .collect();
        let ok = evs
            .iter()
            .filter_map(|v| serde_json::from_value::<Evidence>(v.clone()).ok())
            .all(|e| e.verify());
        let b = json!({ "schema": "reva.evidence-bundle/1", "generator": format!("reva {}", env!("CARGO_PKG_VERSION")), "sessions": [{ "path": s.path, "sha256": s.key.sha256, "arch": s.key.arch }], "integrity_ok": ok, "evidence": evs });
        std::fs::write(
            p,
            serde_json::to_string_pretty(&b).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("{}: {e}", p.display()))?;
        outln!("{} evidencias exportadas a {}", rows.len(), p.display());
        return Ok(());
    }
    if rows.is_empty() {
        outln!("sin evidencias guardadas (usa reva trace o el servidor MCP)");
    }
    for (id, op, _) in rows {
        outln!("{id}  {op}");
    }
    Ok(())
}

pub fn providers(json: bool) -> R<()> {
    let p = reva_insight::providers::list();
    let ext = json!([
        reva_android::jadx::status(),
        reva_capture::tools::status("tshark", "REVA_TSHARK", "Wireshark"),
        reva_capture::tools::status("sigrok-cli", "REVA_SIGROK", "sigrok-cli"),
        reva_capture::tools::status("unsquashfs", "REVA_UNSQUASHFS", "squashfs-tools"),
    ]);
    if json {
        return print_json(&json!({ "providers": p, "external_tools": ext }));
    }
    for x in p.as_array().into_iter().flatten() {
        let ok = x["available"].as_bool().unwrap_or(false);
        outln!(
            "{} {:<8} {:<28} {}",
            if ok { "✓" } else { "·" },
            x["id"].as_str().unwrap_or(""),
            x["name"].as_str().unwrap_or(""),
            if ok {
                x["path"].as_str().unwrap_or("").to_string()
            } else {
                x["remediation"]["hint"].as_str().unwrap_or("").to_string()
            }
        );
    }
    for x in ext.as_array().into_iter().flatten() {
        let ok = x["available"].as_bool().unwrap_or(false);
        let name = x["tool"].as_str().unwrap_or("jadx");
        outln!(
            "{} {:<8} {}",
            if ok { "✓" } else { "·" },
            name,
            if ok {
                x["path"].as_str().unwrap_or("").to_string()
            } else {
                x["remediation"]["hint"].as_str().unwrap_or("").to_string()
            }
        );
    }
    Ok(())
}
