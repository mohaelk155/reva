//! Estado del servidor (sesiones, ledger) y despacho de herramientas.

use crate::catalog::{self, ARTIFACT_TOOLS};
use crate::contract::{self, error_result, page, structured, summarize, text_of};
use crate::{legacy, prompts};
use reva_artifacts::Report;
use reva_core::evidence::{
    AnalysisProfile, Coverage, Evidence, Limitation, Location, RelationshipCoverage, Status,
};
use reva_core::i18n::{self, Lang};
use reva_engine::{rpc, Session};
use reva_insight::Outcome;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub enum TargetKind {
    /// `None` solo mientras una herramienta heredada la tiene prestada.
    Native(Option<Box<Session>>),
    Artifact(Box<Report>),
}

pub struct Target {
    pub id: String,
    pub path: PathBuf,
    pub sha256: String,
    pub arch: Option<String>,
    pub format: String,
    pub kind: TargetKind,
}

pub struct Server {
    pub targets: BTreeMap<String, Target>,
    pub default: Option<String>,
    /// (sesión, evidencia completa)
    pub ledger: Vec<(Option<String>, Evidence)>,
    pub db: Option<Arc<reva_db::Db>>,
    pub lang: Lang,
    counter: u64,
    /// Capturas de proceso guardadas (`save_as`) para compararlas.
    pub captures: BTreeMap<String, Value>,
    /// Permite herramientas que ejecutan programas (stdio: sí; HTTP: solo con --allow-exec).
    pub allow_exec: bool,
}

/// Lo que devuelve una herramienta nueva antes de convertirse en evidencia.
pub(crate) struct Reply {
    pub(crate) summary: String,
    pub(crate) out: Outcome,
    pub(crate) raw: Option<Value>,
    pub(crate) session: Option<String>,
}

pub(crate) fn arg_str<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}
pub(crate) fn arg_u(a: &Value, k: &str, d: usize) -> usize {
    a.get(k).and_then(Value::as_u64).map_or(d, |x| x as usize)
}
pub(crate) fn arg_b(a: &Value, k: &str, d: bool) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(d)
}

pub(crate) fn outcome(result: Value, coverage: Coverage) -> Outcome {
    Outcome {
        result,
        coverage,
        locations: vec![],
        limitations: vec![],
        relationships: RelationshipCoverage::default(),
    }
}

pub(crate) fn report_outcome(r: &Report) -> Outcome {
    Outcome {
        result: json!({ "kind": r.kind, "summary": r.summary, "data": r.data }),
        coverage: r.coverage.clone(),
        locations: r.locations.clone(),
        limitations: r.limitations.clone(),
        relationships: RelationshipCoverage {
            callers: Status::Unknown,
            callees: Status::Unknown,
            references: Status::Unknown,
        },
    }
}

fn hexs(v: u64) -> String {
    format!("{v:#x}")
}

impl Server {
    pub fn new(lang: Lang) -> Self {
        Server {
            targets: BTreeMap::new(),
            default: None,
            ledger: Vec::new(),
            db: Session::default_db(),
            lang,
            counter: 0,
            captures: BTreeMap::new(),
            allow_exec: true,
        }
    }

    /// Abre un objetivo (nativo si el motor lo acepta; si no, artefacto).
    pub fn open(
        &mut self,
        path: &Path,
        arch: Option<&str>,
        kind: Option<&str>,
    ) -> Result<String, String> {
        // volcados ELF (ET_CORE) y ejecutables DOS sin PE van como artefactos
        let not_native = path.is_file()
            && std::fs::read(path).is_ok_and(|b| {
                (b.starts_with(b"\x7fELF") || b.starts_with(b"MZ")) && !reva_artifacts::is_native(&b)
            });
        let native_kind = kind.is_none_or(|k| k == "native") && !not_native;
        let mut native_err = None;
        let target = if path.is_file() && native_kind {
            match Session::open_persistent(path, arch, self.db.clone()) {
                Ok(s) => Some(Target {
                    id: String::new(),
                    path: path.to_path_buf(),
                    sha256: s.key.sha256.clone(),
                    arch: Some(s.key.arch.clone()),
                    format: "native".into(),
                    kind: TargetKind::Native(Some(Box::new(s))),
                }),
                Err(e) => {
                    native_err = Some(e);
                    None
                }
            }
        } else {
            None
        };
        let target = match target {
            Some(t) => t,
            None => {
                let r = reva_inspect::inspect_path(path, kind.filter(|k| *k != "native")).map_err(|e| match &native_err {
                    Some(n) => format!("invalid_request: no es un binario nativo ({n}) ni un artefacto reconocido ({e})"),
                    None => format!("invalid_request: {e}"),
                })?;
                let sha = if path.is_file() {
                    std::fs::read(path)
                        .map(|b| reva_artifacts::util::sha256(&b))
                        .unwrap_or_default()
                } else {
                    reva_core::evidence::sha256_hex(path.to_string_lossy().as_bytes())
                };
                Target {
                    id: String::new(),
                    path: path.to_path_buf(),
                    sha256: sha,
                    arch: None,
                    format: r.kind.clone(),
                    kind: TargetKind::Artifact(Box::new(r)),
                }
            }
        };
        self.counter += 1;
        let id = format!(
            "s{}_{}",
            self.counter,
            target.sha256.get(..8).unwrap_or("0")
        );
        self.targets.insert(
            id.clone(),
            Target {
                id: id.clone(),
                ..target
            },
        );
        self.default = Some(id.clone());
        Ok(id)
    }

    pub(crate) fn sid(&self, a: &Value, key: &str) -> Result<String, String> {
        match arg_str(a, key) {
            Some(s) if self.targets.contains_key(s) => Ok(s.to_string()),
            Some(s) => Err(format!(
                "invalid_request: sesión desconocida {s} (usa reva_binary_session)"
            )),
            None => self.default.clone().ok_or_else(|| {
                "invalid_request: no hay sesión abierta: usa reva_open_binary".to_string()
            }),
        }
    }

    fn native(&self, id: &str) -> Result<&Session, String> {
        match self.targets.get(id).map(|t| &t.kind) {
            Some(TargetKind::Native(Some(s))) => Ok(s),
            Some(TargetKind::Native(None)) => Err("invalid_request: sesión ocupada".into()),
            Some(TargetKind::Artifact(r)) => Err(format!("capability_unavailable: la sesión {id} es un artefacto ({}), no un binario nativo; usa reva_inspect_artifact", r.kind)),
            None => Err(format!("invalid_request: sesión desconocida {id}")),
        }
    }

    fn profile(&self, session: Option<&str>) -> AnalysisProfile {
        let mut p = AnalysisProfile::default();
        if let Some(t) = session.and_then(|s| self.targets.get(s)) {
            p.target_sha256 = Some(t.sha256.clone());
            p.arch = t.arch.clone();
            p.format = Some(t.format.clone());
            if t.format != "native" {
                p.name = "reva-artifacts".into();
            }
        }
        p
    }

    fn record(&mut self, session: Option<&str>, ev: &Evidence) {
        if self
            .ledger
            .iter()
            .any(|(_, e)| e.evidence_id == ev.evidence_id)
        {
            return;
        }
        self.ledger.push((session.map(str::to_string), ev.clone()));
        if let (Some(db), Some(t)) = (&self.db, session.and_then(|s| self.targets.get(s))) {
            let k = reva_db::Key {
                sha256: t.sha256.clone(),
                arch: t.arch.clone().unwrap_or_else(|| t.format.clone()),
            };
            let _ = db.save_evidence(
                &k,
                &ev.evidence_id,
                &ev.operation,
                &serde_json::to_string(ev).unwrap_or_default(),
            );
        }
    }

    /// Evidencia + respuesta MCP (con `detail`).
    fn finish(&mut self, op: &str, a: &Value, r: Reply) -> Value {
        let mut ev = Evidence::new(op, r.out.result)
            .profile(self.profile(r.session.as_deref()))
            .coverage(r.out.coverage)
            .locations(r.out.locations)
            .relationships(r.out.relationships);
        for l in r.out.limitations {
            ev = ev.limitation(l);
        }
        if let Some(raw) = r.raw {
            ev = ev.raw(raw);
        }
        let full = ev.finish();
        self.record(r.session.as_deref(), &full);
        let complete = arg_str(a, "detail") == Some("complete");
        let shown = if complete {
            full
        } else {
            let (s, cut) = summarize(&full.normalized_result, 40, 600, 0);
            if cut || full.raw_result.is_some() {
                let mut e = Evidence::new(op, s)
                    .profile(full.analysis_profile.clone())
                    .coverage(full.coverage.clone())
                    .locations(full.locations.iter().take(40).cloned())
                    .relationships(full.relationship_coverage.clone())
                    .parent(&full.evidence_id);
                for l in &full.limitations {
                    e = e.limitation(l.clone());
                }
                e.finish()
            } else {
                full
            }
        };
        let summary = if self.lang == Lang::En {
            i18n::messages().localize(&r.summary)
        } else {
            r.summary
        };
        json!({ "content": [{ "type": "text", "text": text_of(&summary, &shown.normalized_result, 60_000) }], "structuredContent": structured(&shown) })
    }

    /// Herramientas heredadas: misma salida de texto + evidencia estructurada.
    fn call_legacy(&mut self, name: &str, a: &Value) -> Value {
        let sid = if name == "reva_open" {
            None
        } else {
            self.sid(a, "session_id").ok()
        };
        let mut borrowed: Option<Session> = None;
        if let Some(id) = &sid {
            if let Some(Target {
                kind: TargetKind::Native(s),
                ..
            }) = self.targets.get_mut(id)
            {
                borrowed = s.take().map(|b| *b);
            }
        }
        let res = legacy::call_tool(&mut borrowed, name, a);
        let mut out_sid = sid.clone();
        if name == "reva_open" {
            if let (Ok(_), Some(s)) = (&res, borrowed.take()) {
                self.counter += 1;
                let id = format!("s{}_{}", self.counter, s.key.sha256.get(..8).unwrap_or("0"));
                let t = Target {
                    id: id.clone(),
                    path: s.path.clone(),
                    sha256: s.key.sha256.clone(),
                    arch: Some(s.key.arch.clone()),
                    format: "native".into(),
                    kind: TargetKind::Native(Some(Box::new(s))),
                };
                self.targets.insert(id.clone(), t);
                self.default = Some(id.clone());
                out_sid = Some(id);
            }
        } else if let Some(id) = &sid {
            if let Some(Target {
                kind: TargetKind::Native(s),
                ..
            }) = self.targets.get_mut(id)
            {
                *s = borrowed.map(Box::new);
            }
        }
        match res {
            Ok(mut v) => {
                legacy::hexify(&mut v);
                let text = serde_json::to_string_pretty(&v).unwrap_or_default();
                let ev = Evidence::new(name, v)
                    .profile(self.profile(out_sid.as_deref()))
                    .coverage(Coverage::unknown(
                        "herramienta heredada: cobertura no declarada",
                    ))
                    .finish();
                self.record(out_sid.as_deref(), &ev);
                json!({ "content": [{ "type": "text", "text": text }], "structuredContent": structured(&ev) })
            }
            Err(e) => {
                let msg = if self.lang == Lang::En {
                    i18n::messages().localize(&e)
                } else {
                    e
                };
                let mut r = error_result(&msg);
                // texto idéntico al de antes (solo el mensaje)
                r["content"] = json!([{ "type": "text", "text": msg }]);
                r
            }
        }
    }

    pub fn tools_list(&self) -> Value {
        let mut t: Vec<Value> = legacy::tools().as_array().cloned().unwrap_or_default();
        // las heredadas aceptan además session_id
        for x in t.iter_mut() {
            if let Some(p) = x["inputSchema"]["properties"].as_object_mut() {
                p.insert(
                    "session_id".into(),
                    json!({ "type": "string", "description": "Sesión (opcional)" }),
                );
            }
        }
        t.extend(catalog::listing(self.lang == Lang::En));
        apply_schema_profiles(&mut t);
        json!(t)
    }

    pub fn call(&mut self, name: &str, a: &Value) -> Value {
        const LEGACY: &[&str] = &[
            "reva_open",
            "reva_info",
            "reva_functions",
            "reva_function",
            "reva_xrefs",
            "reva_strings",
            "reva_classes",
            "reva_decompile",
            "reva_swift",
            "reva_demangle",
            "reva_search",
            "reva_read",
            "reva_audit",
            "reva_emulate",
            "reva_rename",
            "reva_comment",
        ];
        if LEGACY.contains(&name) {
            return self.call_legacy(name, a);
        }
        let res = i18n::with_lang(Lang::Es, || self.dispatch(name, a));
        match res {
            Ok(r) => self.finish(name, a, r),
            Err(e) => error_result(&if self.lang == Lang::En {
                i18n::messages().localize(&e)
            } else {
                e
            }),
        }
    }

    fn artifact_report(
        &mut self,
        a: &Value,
        kind: Option<&str>,
    ) -> Result<(Report, Option<String>), String> {
        if let Some(p) = arg_str(a, "path") {
            let r = reva_inspect::inspect_path(Path::new(p), kind)
                .map_err(|e| format!("invalid_request: {e}"))?;
            return Ok((r, None));
        }
        let id = self.sid(a, "session_id")?;
        let t = self
            .targets
            .get(&id)
            .ok_or("invalid_request: sesión desconocida")?;
        match &t.kind {
            TargetKind::Artifact(r) if kind.is_none_or(|k| k == r.kind) => {
                Ok(((**r).clone(), Some(id)))
            }
            _ => {
                let p = t.path.clone();
                let r = reva_inspect::inspect_path(&p, kind)
                    .map_err(|e| format!("invalid_request: {e}"))?;
                Ok((r, Some(id)))
            }
        }
    }

    fn dispatch(&mut self, name: &str, a: &Value) -> Result<Reply, String> {
        let off = arg_u(a, "offset", 0);
        let lim = arg_u(a, "limit", 100).clamp(1, 5000);
        let filter = arg_str(a, "filter").map(str::to_lowercase);
        // ---- artefactos
        if let Some(&(_, kind, _, _)) = ARTIFACT_TOOLS.iter().find(|t| t.0 == name) {
            let path = arg_str(a, "path").map(PathBuf::from);
            let k = match kind {
                "model" => None,
                "plist" => path
                    .as_ref()
                    .filter(|p| p.is_dir())
                    .map(|_| "apple_bundle")
                    .or_else(|| {
                        let ext = path
                            .as_ref()
                            .and_then(|p| p.extension())
                            .map(|e| e.to_string_lossy().to_ascii_lowercase());
                        Some(
                            if matches!(
                                ext.as_deref(),
                                Some("mobileprovision" | "provisionprofile")
                            ) {
                                "mobileprovision"
                            } else {
                                "plist"
                            },
                        )
                    }),
                k => Some(k),
            };
            let (r, sid) = self.artifact_report(a, k)?;
            if kind == "model" && !matches!(r.kind.as_str(), "gguf" | "safetensors") {
                return Err(format!(
                    "invalid_request: no es un modelo GGUF/safetensors (detectado: {})",
                    r.kind
                ));
            }
            let mut out = report_outcome(&r);
            let mut summary = r.summary.clone();
            if kind == "dotnet" {
                if let (Some(m), Some(p)) = (arg_str(a, "method"), path.as_ref()) {
                    let b = std::fs::read(p).map_err(|e| e.to_string())?;
                    let img = reva_dotnet::open(&b)?;
                    let rows = reva_dotnet::find_methods(&img, m);
                    if rows.is_empty() {
                        return Err(format!("invalid_request: método no encontrado: {m}"));
                    }
                    let il: Vec<Value> = rows
                        .iter()
                        .filter_map(|r| reva_dotnet::method_il(&img, *r, 20_000).ok())
                        .collect();
                    summary = format!("CIL de {m} ({} coincidencias)", il.len());
                    out.result = json!({ "kind": "dotnet_method", "methods": il });
                }
            }
            if kind == "firmware" {
                if let (Some(dst), Some(p)) = (arg_str(a, "extract_to"), path.as_ref()) {
                    let b = std::fs::read(p).map_err(|e| e.to_string())?;
                    let x = reva_firmware::extract(&b, Path::new(dst))?;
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
                    let tri = reva_firmware::triage_extracted(&ex);
                    summary = format!(
                        "{} — {} ficheros extraídos en {dst}, {} hallazgos",
                        r.summary,
                        ex.len(),
                        tri.len()
                    );
                    out.result["extraction"] = x;
                    out.result["triage"] = json!(tri);
                }
            }
            return Ok(Reply {
                summary,
                out,
                raw: None,
                session: sid,
            });
        }
        if let Some(r) = crate::extra::dispatch(self, name, a) {
            return r;
        }
        Ok(match name {
            "reva_open_binary" => {
                let p = arg_str(a, "path").ok_or("invalid_request: falta path")?;
                let id = self.open(Path::new(p), arg_str(a, "arch"), arg_str(a, "kind"))?;
                let t = self.targets.get(&id).ok_or("invalid_request")?;
                let info = match &t.kind {
                    TargetKind::Native(Some(s)) => rpc::call(s, "info", &json!({}))?,
                    TargetKind::Artifact(r) => json!({ "kind": r.kind, "summary": r.summary }),
                    TargetKind::Native(None) => Value::Null,
                };
                let summary = format!("sesión {id} abierta: {} ({})", t.path.display(), t.format);
                Reply {
                    summary,
                    out: outcome(
                        json!({ "session_id": id, "path": t.path, "sha256": t.sha256, "arch": t.arch, "format": t.format, "info": info }),
                        Coverage::complete(1),
                    ),
                    raw: None,
                    session: Some(id),
                }
            }
            "reva_close_binary" => {
                let id = arg_str(a, "session_id")
                    .ok_or("invalid_request: falta session_id")?
                    .to_string();
                self.targets
                    .remove(&id)
                    .ok_or_else(|| format!("invalid_request: sesión desconocida {id}"))?;
                if self.default.as_deref() == Some(id.as_str()) {
                    self.default = self.targets.keys().last().cloned();
                }
                Reply {
                    summary: format!("sesión {id} cerrada"),
                    out: outcome(
                        json!({ "closed": id, "remaining": self.targets.keys().collect::<Vec<_>>() }),
                        Coverage::complete(1),
                    ),
                    raw: None,
                    session: None,
                }
            }
            "reva_binary_session" => {
                let only = arg_str(a, "session_id");
                let v: Vec<Value> = self
                    .targets
                    .values()
                    .filter(|t| only.is_none_or(|o| o == t.id))
                    .map(|t| {
                        let n = self.ledger.iter().filter(|(s, _)| s.as_deref() == Some(t.id.as_str())).count();
                        json!({ "session_id": t.id, "path": t.path, "format": t.format, "sha256": t.sha256, "arch": t.arch, "evidence": n, "default": self.default.as_deref() == Some(t.id.as_str()) })
                    })
                    .collect();
                let n = v.len() as u64;
                Reply {
                    summary: format!("{n} sesiones abiertas"),
                    out: outcome(
                        json!({ "sessions": v, "ledger_size": self.ledger.len() }),
                        Coverage::complete(n),
                    ),
                    raw: None,
                    session: None,
                }
            }
            "reva_compare_artifacts" => {
                let pa = arg_str(a, "path_a").ok_or("invalid_request: falta path_a")?;
                let pb = arg_str(a, "path_b").ok_or("invalid_request: falta path_b")?;
                let o = reva_insight::compare::compare_artifacts(
                    Path::new(pa),
                    Path::new(pb),
                    arg_str(a, "kind"),
                    arg_u(a, "max", 500),
                )
                .map_err(|e| format!("invalid_request: {e}"))?;
                let n = o.result["differences"].as_array().map_or(0, Vec::len);
                Reply {
                    summary: format!(
                        "{n} diferencias ({} vs {})",
                        o.result["a"]["kind"].as_str().unwrap_or("?"),
                        o.result["b"]["kind"].as_str().unwrap_or("?")
                    ),
                    out: o,
                    raw: None,
                    session: None,
                }
            }
            "reva_analyze_javascript_application" => {
                let p = arg_str(a, "path").ok_or("invalid_request: falta path")?;
                let r = reva_web::analyze_path(Path::new(p))
                    .map_err(|e| format!("invalid_request: {e}"))?;
                Reply {
                    summary: r.summary.clone(),
                    out: report_outcome(&r),
                    raw: None,
                    session: None,
                }
            }
            "reva_inspect_network_capture" | "reva_inspect_pcap" => {
                let p = arg_str(a, "path").ok_or("invalid_request: falta path")?;
                let i = reva_artifacts::Input::from_path(Path::new(p))?;
                let ks = reva_capture::kinds();
                let k = if name == "reva_inspect_pcap" { ks.iter().find(|k| k.id == "pcap") } else { ks.iter().find(|k| (k.sniff)(&i)) }.ok_or("invalid_request: no es una captura reconocida (pcap/pcapng, HAR, SAZ, sigrok, strace, Procmon CSV)")?;
                if !(k.sniff)(&i) {
                    return Err("invalid_request: el fichero no es pcap/pcapng".into());
                }
                let r = (k.inspect)(&i)?;
                let mut out = report_outcome(&r);
                if name == "reva_inspect_pcap" && arg_b(a, "tshark", false) {
                    match reva_capture::tools::tshark_stats(Path::new(p)) {
                        Ok(v) => out.result["tshark"] = v,
                        Err(e) => out.limitations.push(Limitation::new("provider_missing", e)),
                    }
                }
                Reply {
                    summary: r.summary.clone(),
                    out,
                    raw: None,
                    session: None,
                }
            }
            "reva_inspect_artifact" => {
                let (r, sid) = self.artifact_report(a, arg_str(a, "kind"))?;
                Reply {
                    summary: r.summary.clone(),
                    out: report_outcome(&r),
                    raw: None,
                    session: sid,
                }
            }
            "reva_analyze_android_apk" => {
                let p = arg_str(a, "path").ok_or("invalid_request: falta path")?;
                let i = reva_artifacts::Input::from_path(Path::new(p))?;
                if let Some(m) = arg_str(a, "method") {
                    let dx = reva_android::dex_files(&i.bytes)?;
                    let found = reva_android::find_methods(&dx, m, 20);
                    if found.is_empty() {
                        return Err(format!("invalid_request: método no encontrado: {m}"));
                    }
                    let v: Vec<Value> = found
                        .iter()
                        .map(|f| reva_android::method_detail(&dx, f, 5000))
                        .collect();
                    let locs = found
                        .iter()
                        .map(|f| Location::file(f.method.clone()).fact(format!("dex #{}", f.dex)))
                        .collect();
                    let n = v.len() as u64;
                    Reply {
                        summary: format!("{n} métodos coinciden con {m}"),
                        out: Outcome {
                            result: json!({ "methods": v }),
                            coverage: Coverage::complete(n),
                            locations: locs,
                            limitations: vec![],
                            relationships: RelationshipCoverage {
                                callers: Status::Unknown,
                                callees: Status::Complete,
                                references: Status::Complete,
                            },
                        },
                        raw: None,
                        session: None,
                    }
                } else {
                    let r = reva_android::analyze(&i, None)?;
                    let mut out = report_outcome(&r);
                    if let Some(dst) = arg_str(a, "jadx_out") {
                        match reva_android::jadx::decompile(
                            Path::new(p),
                            Path::new(dst),
                            Duration::from_secs(600),
                        ) {
                            Ok(v) => out.result["jadx"] = v,
                            Err(e) => out
                                .limitations
                                .push(Limitation::new(contract::classify(&e).0, e)),
                        }
                    }
                    Reply {
                        summary: r.summary.clone(),
                        out,
                        raw: None,
                        session: None,
                    }
                }
            }
            "reva_capabilities" => {
                let tl = self.tools_list();
                let tools: Vec<&str> = tl
                    .as_array()
                    .map(|t| t.iter().filter_map(|x| x["name"].as_str()).collect())
                    .unwrap_or_default();
                let ext = json!([
                    reva_android::jadx::status(),
                    reva_capture::tools::status("tshark", "REVA_TSHARK", "Wireshark"),
                    reva_capture::tools::status("sigrok-cli", "REVA_SIGROK", "sigrok-cli"),
                    reva_capture::tools::status("unsquashfs", "REVA_UNSQUASHFS", "squashfs-tools"),
                    reva_capture::tools::status(
                        "jefferson",
                        "REVA_JEFFERSON",
                        "pip install jefferson"
                    ),
                    reva_capture::tools::status(
                        "ubireader_extract_files",
                        "REVA_UBIREADER",
                        "pip install ubi_reader"
                    ),
                ]);
                let n = tools.len() as u64;
                Reply {
                    summary: format!(
                        "{n} herramientas, {} formatos de fichero",
                        reva_inspect::kinds().len()
                    ),
                    out: outcome(
                        json!({ "version": env!("CARGO_PKG_VERSION"), "language": self.lang.code(), "native_formats": ["Mach-O (fat, dylib)", "ELF", "PE"], "native_archs": ["arm64", "arm64e", "x86_64", "x86"], "artifact_formats": reva_inspect::catalog(), "tools": tools, "prompts": prompts::list(self.lang == Lang::En), "external_tools": ext, "providers": reva_insight::providers::list(), "managed_tools": reva_backends::registry::list(), "live": reva_live::status(), "mcp_bridges": reva_backends::mcpclient::bridges().into_iter().map(|(n, u)| json!({ "bridge": n, "url": u })).collect::<Vec<_>>(), "exec_enabled": self.allow_exec }),
                        Coverage::complete(n),
                    ),
                    raw: None,
                    session: None,
                }
            }
            "reva_providers" => {
                if let (Some(pid), Some(p)) = (arg_str(a, "provider"), arg_str(a, "path")) {
                    let v = reva_insight::providers::disassemble(
                        pid,
                        Path::new(p),
                        arg_str(a, "symbol"),
                        Duration::from_secs(120),
                        4 << 20,
                    )?;
                    let o = Outcome {
                        result: v,
                        coverage: Coverage::unknown("salida del proveedor externo"),
                        locations: vec![Location::file(p.to_string())],
                        limitations: vec![],
                        relationships: RelationshipCoverage::default(),
                    };
                    let mut prof_out = o;
                    prof_out.limitations.push(Limitation::new(
                        "external_provider",
                        format!("resultado de {pid}: no verificado por Reva"),
                    ));
                    return Ok(Reply {
                        summary: format!("desensamblado con {pid}"),
                        out: prof_out,
                        raw: None,
                        session: None,
                    });
                }
                let l = reva_insight::providers::list();
                let n = l.as_array().map_or(0, Vec::len) as u64;
                let avail = l
                    .as_array()
                    .map_or(0, |x| x.iter().filter(|p| p["available"] == true).count());
                Reply {
                    summary: format!("{avail}/{n} proveedores disponibles"),
                    out: outcome(json!({ "providers": l }), Coverage::complete(n)),
                    raw: None,
                    session: None,
                }
            }
            "reva_guided_workflows" => {
                let w = prompts::workflows(self.lang == Lang::En, arg_str(a, "goal"));
                let n = w.as_array().map_or(0, Vec::len) as u64;
                Reply {
                    summary: format!("{n} flujos guiados"),
                    out: outcome(json!({ "workflows": w }), Coverage::complete(n)),
                    raw: None,
                    session: None,
                }
            }
            "reva_plan_process_capture" => {
                let focus: Vec<&str> = a
                    .get("focus")
                    .and_then(Value::as_array)
                    .map(|v| v.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let plan = reva_capture::process::plan(
                    arg_str(a, "target").ok_or("invalid_request: falta target")?,
                    arg_str(a, "platform").unwrap_or("linux"),
                    arg_u(a, "seconds", 60) as u32,
                    &focus,
                );
                Reply {
                    summary: "plan de captura (no se ha ejecutado nada)".into(),
                    out: Outcome {
                        result: plan,
                        coverage: Coverage::complete(1),
                        locations: vec![],
                        limitations: vec![Limitation::new(
                            "not_executed",
                            "Reva no ejecuta capturas: revisa y lanza los comandos tú",
                        )],
                        relationships: RelationshipCoverage::default(),
                    },
                    raw: None,
                    session: None,
                }
            }
            "reva_get_evidence_bundle" | "reva_export_evidence_bundle" => {
                if name == "reva_export_evidence_bundle" {
                    if let Some(vp) = arg_str(a, "verify_path") {
                        let txt = std::fs::read_to_string(vp)
                            .map_err(|e| format!("invalid_request: {vp}: {e}"))?;
                        let b: Value = serde_json::from_str(&txt)
                            .map_err(|e| format!("invalid_request: JSON inválido: {e}"))?;
                        let evs: Vec<Evidence> = b["evidence"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|e| serde_json::from_value(e.clone()).ok())
                            .collect();
                        let bad: Vec<String> = evs
                            .iter()
                            .filter(|e| !e.verify())
                            .map(|e| e.evidence_id.clone())
                            .collect();
                        if !bad.is_empty() {
                            return Err(format!("evidence_integrity_mismatch: {} evidencias no cuadran con su contenido: {}", bad.len(), bad.join(", ")));
                        }
                        let n = evs.len() as u64;
                        return Ok(Reply {
                            summary: format!("paquete verificado: {n} evidencias íntegras"),
                            out: outcome(
                                json!({ "verified": n, "path": vp }),
                                Coverage::complete(n),
                            ),
                            raw: None,
                            session: None,
                        });
                    }
                }
                let sid = arg_str(a, "session_id");
                let ids: Vec<&str> = a
                    .get("evidence_ids")
                    .and_then(Value::as_array)
                    .map(|v| v.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let op = arg_str(a, "operation");
                let mut evs: Vec<&Evidence> = self
                    .ledger
                    .iter()
                    .filter(|(s, e)| {
                        sid.is_none_or(|x| s.as_deref() == Some(x))
                            && (ids.is_empty() || ids.contains(&e.evidence_id.as_str()))
                            && op.is_none_or(|o| e.operation == o)
                    })
                    .map(|(_, e)| e)
                    .collect();
                // ids pedidos que no están en memoria: buscar en la base de datos
                let mut from_db = Vec::new();
                if let Some(db) = &self.db {
                    for id in &ids {
                        if !evs.iter().any(|e| e.evidence_id == *id) {
                            if let Ok(Some(j)) = db.evidence_by_id(id) {
                                if let Ok(e) = serde_json::from_str::<Evidence>(&j) {
                                    from_db.push(e);
                                }
                            }
                        }
                    }
                }
                evs.extend(from_db.iter());
                let all_ok = evs.iter().all(|e| e.verify());
                let bundle = json!({ "schema": "reva.evidence-bundle/1", "generator": format!("reva {}", env!("CARGO_PKG_VERSION")), "sessions": self.targets.values().map(|t| json!({ "session_id": t.id, "path": t.path, "sha256": t.sha256, "arch": t.arch, "format": t.format })).collect::<Vec<_>>(), "integrity_ok": all_ok, "evidence": evs });
                let n = evs.len() as u64;
                if name == "reva_export_evidence_bundle" {
                    let p =
                        arg_str(a, "path").ok_or("invalid_request: falta path (o verify_path)")?;
                    std::fs::write(p, serde_json::to_string_pretty(&bundle).unwrap_or_default())
                        .map_err(|e| format!("invalid_request: {p}: {e}"))?;
                    Reply {
                        summary: format!("{n} evidencias exportadas a {p}"),
                        out: Outcome {
                            result: json!({ "path": p, "evidence": n, "integrity_ok": all_ok }),
                            coverage: Coverage::complete(n),
                            locations: vec![Location::file(p.to_string())],
                            limitations: vec![],
                            relationships: RelationshipCoverage::default(),
                        },
                        raw: None,
                        session: None,
                    }
                } else {
                    Reply {
                        summary: format!(
                            "{n} evidencias (integridad {})",
                            if all_ok { "ok" } else { "FALLIDA" }
                        ),
                        out: outcome(bundle, Coverage::complete(n)),
                        raw: None,
                        session: None,
                    }
                }
            }
            // ---- comparación entre sesiones
            "reva_compare_functions" => {
                let sa = self
                    .sid(a, "session_a")
                    .or_else(|_| self.sid(a, "session_id"))?;
                let sb = if arg_str(a, "session_b").is_some() {
                    self.sid(a, "session_b")?
                } else {
                    sa.clone()
                };
                let (fa, fb) = (
                    arg_str(a, "function_a").ok_or("invalid_request: falta function_a")?,
                    arg_str(a, "function_b").ok_or("invalid_request: falta function_b")?,
                );
                let o = reva_insight::compare::compare_functions(
                    self.native(&sa)?,
                    fa,
                    self.native(&sb)?,
                    fb,
                )
                .map_err(|e| format!("invalid_request: {e}"))?;
                Reply {
                    summary: format!("veredicto: {}", o.result["verdict"].as_str().unwrap_or("?")),
                    out: o,
                    raw: None,
                    session: Some(sa),
                }
            }
            "reva_match_native_functions" | "reva_find_changed_behavior" => {
                let sa = self.sid(a, "session_a")?;
                let sb = self.sid(a, "session_b")?;
                let (x, y) = (self.native(&sa)?, self.native(&sb)?);
                if name == "reva_match_native_functions" {
                    let o = reva_insight::compare::match_functions(x, y, off, lim);
                    Reply {
                        summary: format!(
                            "{} pares emparejados",
                            o.result["pairs"].as_array().map_or(0, Vec::len)
                        ),
                        out: o,
                        raw: None,
                        session: Some(sb),
                    }
                } else {
                    let o =
                        reva_insight::compare::find_changed_behavior(x, y, arg_u(a, "max", 200));
                    Reply {
                        summary: format!("{} cambios de comportamiento", o.result["total_changes"]),
                        out: o,
                        raw: None,
                        session: Some(sb),
                    }
                }
            }
            _ => {
                let sid = self.sid(a, "session_id")?;
                let s = self.native(&sid)?;
                let r = native_tool(
                    s,
                    name,
                    a,
                    off,
                    lim,
                    filter.as_deref(),
                    &self
                        .ledger
                        .iter()
                        .filter(|(x, _)| x.as_deref() == Some(sid.as_str()))
                        .map(|(_, e)| serde_json::to_value(e).unwrap_or(Value::Null))
                        .collect::<Vec<_>>(),
                )?;
                Reply {
                    session: Some(sid),
                    ..r
                }
            }
        })
    }
}

/// Esquema de salida (evidencia o error) según REVA_MCP_OUTPUT_SCHEMA_PROFILE
/// (`compact` ≤ 4096 bytes, `full`, u `off` por defecto) y esquemas de entrada
/// compactos con REVA_MCP_INPUT_SCHEMA=compact (sin descripciones).
pub fn output_schema(profile: &str) -> Option<Value> {
    match profile {
        "compact" => Some(json!({
            "type": "object",
            "properties": {
                "evidence_id": { "type": "string" }, "schema": { "type": "string" }, "operation": { "type": "string" },
                "normalized_result": {}, "raw_result": {}, "analysis_profile": { "type": "object" },
                "coverage": { "type": "object", "properties": { "status": { "type": "string", "enum": ["complete", "partial", "unknown"] }, "next_offset": { "type": "integer" }, "exhausted": { "type": "boolean" } } },
                "locations": { "type": "array" }, "limitations": { "type": "array" }, "relationship_coverage": { "type": "object" },
                "parent_evidence_id": { "type": "string" }, "error": { "type": "object" }
            }
        })),
        "full" => Some(json!({
            "type": "object",
            "description": "Evidencia reva.evidence/1 (o un error tipado en `error`)",
            "properties": {
                "evidence_id": { "type": "string", "description": "ev_ + SHA-256 del JSON canónico" },
                "schema": { "type": "string", "const": "reva.evidence/1" },
                "operation": { "type": "string" },
                "normalized_result": { "description": "Resultado de la herramienta" },
                "raw_result": {},
                "analysis_profile": { "type": "object", "properties": { "target": { "type": "string" }, "sha256": { "type": "string" }, "arch": { "type": "string" }, "engine": { "type": "string" } } },
                "coverage": { "type": "object", "properties": { "status": { "type": "string", "enum": ["complete", "partial", "unknown"] }, "examined": { "type": "integer" }, "total": { "type": "integer" }, "next_offset": { "type": "integer" }, "exhausted": { "type": "boolean" }, "note": { "type": "string" } }, "required": ["status", "exhausted"] },
                "locations": { "type": "array", "items": { "type": "object", "properties": { "address": { "type": "string" }, "function": { "type": "string" }, "path": { "type": "string" }, "offset": { "type": "integer" }, "fact": { "type": "string" }, "kind": { "type": "string", "enum": ["observed", "inferred"] } } } },
                "limitations": { "type": "array", "items": { "type": "object", "properties": { "code": { "type": "string" }, "message": { "type": "string" } } } },
                "relationship_coverage": { "type": "object" },
                "claims": { "type": "array" },
                "parent_evidence_id": { "type": "string" },
                "error": { "type": "object", "properties": { "code": { "type": "string" }, "message": { "type": "string" }, "remediation": { "type": "object" } } }
            }
        })),
        _ => None,
    }
}

fn strip_descriptions(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("description");
            m.remove("default");
            for x in m.values_mut() {
                strip_descriptions(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(strip_descriptions),
        _ => {}
    }
}

fn apply_schema_profiles(tools: &mut [Value]) {
    let out = std::env::var("REVA_MCP_OUTPUT_SCHEMA_PROFILE").unwrap_or_default();
    let compact_in = std::env::var("REVA_MCP_INPUT_SCHEMA").is_ok_and(|v| v == "compact");
    let schema = output_schema(out.as_str());
    for t in tools.iter_mut() {
        if let Some(s) = &schema {
            t["outputSchema"] = s.clone();
        }
        if compact_in {
            if let Some(p) = t.get_mut("inputSchema").and_then(|i| i.get_mut("properties")) {
                strip_descriptions(p);
            }
        }
    }
}

fn target(s: &Session, a: &Value, key: &str) -> Result<u64, String> {
    let t = arg_str(a, key).ok_or_else(|| format!("invalid_request: falta {key}"))?;
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16)
            .map_err(|_| format!("invalid_request: dirección inválida: {t}"));
    }
    s.p()
        .an
        .resolve(t)
        .ok_or_else(|| format!("invalid_request: no existe: {t}"))
}

fn native_tool(
    s: &Session,
    name: &str,
    a: &Value,
    off: usize,
    lim: usize,
    filter: Option<&str>,
    ledger: &[Value],
) -> Result<Reply, String> {
    let p = s.p();
    let an = &p.an;
    let none = |summary: String, out: Outcome| {
        Ok(Reply {
            summary,
            out,
            raw: None,
            session: None,
        })
    };
    let ins = |o: reva_insight::Outcome| o;
    match name {
        "reva_inspect_binary_layout" | "reva_inspect_sections" => {
            let info = rpc::call(s, "info", &json!({}))?;
            let segs = rpc::call(s, "segments", &json!({}))?;
            let mut v = json!({ "info": info, "sections": segs });
            legacy::hexify(&mut v);
            if name == "reva_inspect_binary_layout" {
                v["imports"] = json!(an.stubs.len());
                v["exports"] = json!(p.img.exports.len());
                v["format"] = json!(p.img.header.filetype.name());
            }
            let n = segs.as_array().map_or(0, Vec::len) as u64;
            none(
                format!(
                    "{} ({}), {} secciones, {} funciones",
                    s.file_name,
                    p.img.arch().name(),
                    n,
                    an.functions.len()
                ),
                outcome(v, Coverage::complete(n)),
            )
        }
        "reva_list_procedures" | "reva_search_procedures" => {
            let q = if name == "reva_search_procedures" {
                arg_str(a, "query").map(str::to_lowercase)
            } else {
                filter.map(str::to_string)
            };
            let items: Vec<Value> = an
                .functions
                .iter()
                .filter(|f| {
                    q.as_ref().is_none_or(|q| {
                        f.name.to_lowercase().contains(q) || f.objc_method.as_deref().is_some_and(|m| m.to_lowercase().contains(q)) || reva_analysis::demangle::demangle(&f.name).is_some_and(|d| d.to_lowercase().contains(q))
                    })
                })
                .map(|f| json!({ "address": hexs(f.start), "size": f.size(), "name": f.name, "objc_method": f.objc_method, "instructions": f.insn_count }))
                .collect();
            let total = items.len();
            let (pg, cov) = page(items, off, lim);
            none(
                format!("{} de {total} funciones", pg.len()),
                outcome(json!({ "items": pg, "total": total }), cov),
            )
        }
        "reva_list_strings" | "reva_search_strings" => {
            let q = if name == "reva_search_strings" {
                arg_str(a, "query").map(str::to_lowercase)
            } else {
                filter.map(str::to_string)
            };
            let cat = arg_str(a, "category");
            let items: Vec<Value> = an
                .strings
                .iter()
                .filter(|st| {
                    !matches!(
                        format!("{:?}", st.kind).to_lowercase().as_str(),
                        "objcmethname" | "objcclassname" | "objcmethtype"
                    )
                })
                .filter(|st| {
                    q.as_ref()
                        .is_none_or(|q| st.value.to_lowercase().contains(q))
                })
                .filter(|st| {
                    cat.is_none_or(|c| {
                        serde_json::to_value(st)
                            .ok()
                            .is_some_and(|v| v["category"].as_str() == Some(c))
                    })
                })
                .map(|st| {
                    let mut v = serde_json::to_value(st).unwrap_or(Value::Null);
                    if name == "reva_search_strings" {
                        let users: Vec<String> = an
                            .string_xrefs(st)
                            .iter()
                            .filter_map(|x| {
                                an.function_containing(x.from)
                                    .map(|f| format!("{} @ {:#x}", f.name, x.from))
                            })
                            .take(20)
                            .collect();
                        v["referenced_by"] = json!(users);
                    }
                    legacy::hexify(&mut v);
                    v
                })
                .collect();
            let total = items.len();
            let (pg, cov) = page(items, off, lim);
            none(
                format!("{} de {total} strings", pg.len()),
                outcome(json!({ "items": pg, "total": total }), cov),
            )
        }
        "reva_list_names" => {
            let all = rpc::call(s, "names", &json!({}))?;
            let items: Vec<Value> = all
                .as_array()
                .into_iter()
                .flatten()
                .filter(|x| {
                    filter.is_none_or(|q| x[1].as_str().unwrap_or("").to_lowercase().contains(q))
                })
                .map(|x| json!({ "address": hexs(x[0].as_u64().unwrap_or(0)), "name": x[1] }))
                .collect();
            let total = items.len();
            let (pg, cov) = page(items, off, lim);
            none(
                format!("{} de {total} nombres", pg.len()),
                outcome(json!({ "items": pg, "total": total }), cov),
            )
        }
        "reva_inspect_imports" => {
            let mut v = json!({ "imports": rpc::call(s, "imports", &json!({}))?, "exports": rpc::call(s, "exports", &json!({}))?, "entries": rpc::call(s, "entries", &json!({}))? });
            legacy::hexify(&mut v);
            let n = an.stubs.len() as u64;
            none(
                format!("{n} imports, {} exports", p.img.exports.len()),
                outcome(v, Coverage::complete(n)),
            )
        }
        "reva_analyze_function" => {
            let ea = target(s, a, "target")?;
            let f = an
                .function_containing(ea)
                .ok_or_else(|| format!("invalid_request: {ea:#x} no está en ninguna función"))?;
            let callers = reva_insight::graph::callers(s, f.start);
            let callees = reva_insight::graph::callees(s, f);
            let indirect = reva_insight::graph::unresolved_indirect(s, f);
            let strings: Vec<Value> = an
                .xrefs_from_range(f.start, f.end)
                .iter()
                .filter_map(|x| {
                    an.string_at(x.to)
                        .map(|st| json!({ "at": hexs(x.from), "value": st.value }))
                })
                .collect();
            let edges: usize = f.blocks.iter().map(|b| b.succs.len()).sum();
            let cc = edges as i64 - f.blocks.len() as i64 + 2;
            let mut locs = vec![Location::addr(f.start)
                .function(f.name.clone())
                .fact("inicio de la función")];
            locs.extend(indirect.iter().map(|x| {
                Location::addr(*x)
                    .function(f.name.clone())
                    .fact("llamada/salto indirecto sin resolver")
                    .inferred()
            }));
            let mut lim = vec![];
            if !indirect.is_empty() {
                lim.push(Limitation::new("unresolved_indirect_calls", format!("{} llamadas indirectas sin resolver: la lista de llamadas puede estar incompleta", indirect.len())));
            }
            let res = json!({
                "address": hexs(f.start), "end": hexs(f.end), "name": f.name, "objc_method": f.objc_method, "size": f.size(), "instructions": f.insn_count, "blocks": f.blocks.len(),
                "cyclomatic_complexity": cc, "noreturn": f.noreturn, "thunk_to": f.thunk_to.map(hexs),
                "callers": callers.iter().map(|(c, site)| json!({ "function": reva_insight::graph::node_name(s, *c), "address": hexs(*c), "site": hexs(*site) })).collect::<Vec<_>>(),
                "callees": callees.iter().map(|(t, site, k)| json!({ "target": reva_insight::graph::node_name(s, *t), "address": hexs(*t), "site": hexs(*site), "kind": k })).collect::<Vec<_>>(),
                "strings": strings, "unresolved_indirect": indirect.iter().map(|x| hexs(*x)).collect::<Vec<_>>(),
            });
            let rel = RelationshipCoverage {
                callers: Status::Partial,
                callees: if indirect.is_empty() {
                    Status::Complete
                } else {
                    Status::Partial
                },
                references: Status::Complete,
            };
            none(
                format!(
                    "{}: {} instrucciones, {} bloques, {} llamantes, {} llamadas",
                    f.name,
                    f.insn_count,
                    f.blocks.len(),
                    callers.len(),
                    callees.len()
                ),
                Outcome {
                    result: res,
                    coverage: Coverage::complete(1),
                    locations: locs,
                    limitations: lim,
                    relationships: rel,
                },
            )
        }
        "reva_disassemble" | "reva_read_function_instructions" => {
            let ea = target(s, a, "target")?;
            let lines = rpc::call(s, "disasm", &json!({ "ea": ea }))?;
            let arr = lines.as_array().cloned().unwrap_or_default();
            let items: Vec<Value> = if name == "reva_disassemble" {
                arr.iter()
                    .map(|l| {
                        let lb = l
                            .get("label")
                            .and_then(Value::as_str)
                            .filter(|x| !x.is_empty())
                            .map(|x| format!("{x}:\n"))
                            .unwrap_or_default();
                        json!(format!(
                            "{lb}  {:#x}  {}",
                            l["ea"].as_u64().unwrap_or(0),
                            l["text"].as_str().unwrap_or("")
                        ))
                    })
                    .collect()
            } else {
                arr.iter()
                    .map(|l| {
                        let mut v = l.clone();
                        legacy::hexify(&mut v);
                        v
                    })
                    .collect()
            };
            let total = items.len();
            let (pg, cov) = page(items, off, lim);
            let f = an
                .function_containing(ea)
                .map(|f| f.name.clone())
                .unwrap_or_default();
            let res = if name == "reva_disassemble" {
                json!({ "function": f, "text": pg.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"), "total_lines": total })
            } else {
                json!({ "function": f, "instructions": pg, "total": total })
            };
            none(
                format!("{f}: {} de {total} instrucciones", pg.len()),
                Outcome {
                    result: res,
                    coverage: cov,
                    locations: vec![Location::addr(ea).function(f)],
                    limitations: vec![],
                    relationships: RelationshipCoverage::default(),
                },
            )
        }
        "reva_procedure_callers" => {
            let ea = target(s, a, "target")?;
            let c = reva_insight::graph::callers(s, ea);
            let locs = c
                .iter()
                .map(|(f, site)| {
                    Location::addr(*site)
                        .function(reva_insight::graph::node_name(s, *f))
                        .fact("sitio de llamada")
                })
                .collect();
            let v: Vec<Value> = c.iter().map(|(f, site)| json!({ "caller": reva_insight::graph::node_name(s, *f), "address": hexs(*f), "site": hexs(*site) })).collect();
            let n = v.len() as u64;
            none(
                format!("{n} llamadas a {}", reva_insight::graph::node_name(s, ea)),
                Outcome {
                    result: json!({ "target": reva_insight::graph::node_name(s, ea), "callers": v }),
                    coverage: Coverage::complete(n).with_note("solo llamadas directas"),
                    locations: locs,
                    limitations: vec![Limitation::new(
                        "direct_calls_only",
                        "llamadas por puntero/indirectas no se cuentan",
                    )],
                    relationships: RelationshipCoverage {
                        callers: Status::Partial,
                        callees: Status::Unknown,
                        references: Status::Unknown,
                    },
                },
            )
        }
        "reva_procedure_callees" => {
            let ea = target(s, a, "target")?;
            let f = an
                .function_containing(ea)
                .ok_or("invalid_request: no es una función")?;
            let c = reva_insight::graph::callees(s, f);
            let ind = reva_insight::graph::unresolved_indirect(s, f);
            let v: Vec<Value> = c.iter().map(|(t, site, k)| json!({ "callee": reva_insight::graph::node_name(s, *t), "address": hexs(*t), "site": hexs(*site), "kind": k })).collect();
            let n = v.len() as u64;
            let mut lim = vec![];
            if !ind.is_empty() {
                lim.push(Limitation::new(
                    "unresolved_indirect_calls",
                    format!("{} llamadas indirectas sin resolver", ind.len()),
                ));
            }
            none(
                format!("{} llama a {n} destinos", f.name),
                Outcome {
                    result: json!({ "function": f.name, "callees": v, "unresolved_indirect": ind.iter().map(|x| hexs(*x)).collect::<Vec<_>>() }),
                    coverage: if ind.is_empty() {
                        Coverage::complete(n)
                    } else {
                        Coverage::unknown("hay llamadas indirectas sin resolver")
                    },
                    locations: vec![Location::addr(f.start).function(f.name.clone())],
                    limitations: lim,
                    relationships: RelationshipCoverage {
                        callers: Status::Unknown,
                        callees: if ind.is_empty() {
                            Status::Complete
                        } else {
                            Status::Partial
                        },
                        references: Status::Unknown,
                    },
                },
            )
        }
        "reva_inspect_native_instruction" => {
            let ea = target(s, a, "address")?;
            let mut v = json!({
                "instruction": rpc::call(s, "insn", &json!({ "ea": ea }))?, "describe": rpc::call(s, "describe", &json!({ "ea": ea }))?,
                "function": an.function_containing(ea).map(|f| json!({ "name": f.name, "start": hexs(f.start) })),
                "xrefs_to": rpc::call(s, "xrefs_to", &json!({ "ea": ea }))?, "xrefs_from": rpc::call(s, "xrefs_from", &json!({ "ea": ea }))?,
            });
            legacy::hexify(&mut v);
            if v["instruction"].is_null() {
                return Err(format!("invalid_request: {ea:#x} no es código"));
            }
            none(
                format!(
                    "{ea:#x}: {}",
                    v["instruction"]["text"].as_str().unwrap_or("")
                ),
                Outcome {
                    result: v,
                    coverage: Coverage::complete(1),
                    locations: vec![Location::addr(ea)],
                    limitations: vec![],
                    relationships: RelationshipCoverage {
                        callers: Status::Unknown,
                        callees: Status::Unknown,
                        references: Status::Complete,
                    },
                },
            )
        }
        "reva_get_call_graph" => {
            let o = reva_insight::graph::call_graph(
                s,
                arg_str(a, "root"),
                arg_u(a, "depth", 3),
                arg_str(a, "direction").unwrap_or("callees"),
                arg_u(a, "max_nodes", 1000),
            )
            .map_err(|e| format!("invalid_request: {e}"))?;
            none(
                format!(
                    "{} nodos, {} aristas",
                    o.result["nodes"].as_array().map_or(0, Vec::len),
                    o.result["edges"].as_array().map_or(0, Vec::len)
                ),
                ins(o),
            )
        }
        "reva_trace_call_path" => {
            let o = reva_insight::graph::call_paths(
                s,
                arg_str(a, "from").ok_or("invalid_request: falta from")?,
                arg_str(a, "to").ok_or("invalid_request: falta to")?,
                arg_u(a, "max_depth", 10),
                arg_u(a, "max_paths", 10),
            )
            .map_err(|e| format!("invalid_request: {e}"))?;
            none(
                format!("{} rutas", o.result["paths"].as_array().map_or(0, Vec::len)),
                o,
            )
        }
        "reva_build_call_path" => {
            let o = reva_insight::graph::build_call_path(
                s,
                arg_str(a, "target").ok_or("invalid_request: falta target")?,
                arg_u(a, "max_depth", 12),
                arg_u(a, "max_paths", 10),
            )
            .map_err(|e| format!("invalid_request: {e}"))?;
            none(
                format!(
                    "{} rutas desde puntos de entrada",
                    o.result["paths"].as_array().map_or(0, Vec::len)
                ),
                o,
            )
        }
        "reva_trace_feature" => {
            let o = reva_insight::graph::trace_feature(
                s,
                arg_str(a, "query").ok_or("invalid_request: falta query")?,
                arg_u(a, "depth", 2),
                arg_u(a, "max_functions", 300),
            )
            .map_err(|e| format!("invalid_request: {e}"))?;
            none(
                format!(
                    "{} semillas, {} funciones",
                    o.result["seeds"].as_array().map_or(0, Vec::len),
                    o.result["functions"].as_array().map_or(0, Vec::len)
                ),
                o,
            )
        }
        "reva_trace_native_values" => {
            let o = reva_insight::values::trace_native_values(
                s,
                arg_str(a, "target").ok_or("invalid_request: falta target")?,
                arg_u(a, "max_sites", 20),
                arg_b(a, "emulate", true),
            )
            .map_err(|e| format!("invalid_request: {e}"))?;
            none(
                format!(
                    "{} sitios de llamada",
                    o.result["call_sites"].as_array().map_or(0, Vec::len)
                ),
                o,
            )
        }
        "reva_trace_native_ui_action" => {
            let o = reva_insight::graph::trace_ui_action(
                s,
                arg_str(a, "action").ok_or("invalid_request: falta action")?,
                arg_u(a, "depth", 2),
            )
            .map_err(|e| format!("invalid_request: {e}"))?;
            none(
                format!(
                    "{} handlers, {} registros",
                    o.result["handlers"].as_array().map_or(0, Vec::len),
                    o.result["registrations"].as_array().map_or(0, Vec::len)
                ),
                o,
            )
        }
        "reva_audit_residual_unknowns" => {
            let o = reva_insight::unknowns::residual_unknowns(s, ledger, 200);
            none(
                format!(
                    "{} tipos de desconocido",
                    o.result["unknowns"].as_array().map_or(0, Vec::len)
                ),
                o,
            )
        }
        "reva_emulate_call" => {
            let ea = target(s, a, "address")?;
            let mut v = rpc::call(
                s,
                "emulate_call",
                &json!({ "ea": ea, "max_steps": arg_u(a, "max_steps", 2_000_000) }),
            )?;
            if let Some(o) = v.as_object_mut() {
                if let Some(t) = o.get_mut("trace").and_then(Value::as_array_mut) {
                    let n = t.len();
                    t.drain(..n.saturating_sub(20));
                }
            }
            let ok = v["ok"].as_bool().unwrap_or(false);
            none(
                format!("emulación de {ea:#x}: {}", v["stop"].as_str().unwrap_or("")),
                Outcome {
                    result: v,
                    coverage: Coverage::unknown("ejecución emulada: solo el camino recorrido"),
                    locations: vec![Location::addr(ea).fact("sitio emulado").inferred()],
                    limitations: if ok {
                        vec![]
                    } else {
                        vec![Limitation::new(
                            "emulation_incomplete",
                            "la emulación no terminó con normalidad",
                        )]
                    },
                    relationships: RelationshipCoverage::default(),
                },
            )
        }
        "reva_inspect_analysis_view" => {
            let view = arg_str(a, "view").ok_or("invalid_request: falta view")?;
            let m = match view {
                "overview" => "info",
                "functions" => "functions",
                "strings" => "strings",
                "imports" => "imports",
                "exports" => "exports",
                "entries" => "entries",
                "classes" => "classes",
                "swift" => "swift",
                "segments" => "segments",
                "coverage" => {
                    let c = serde_json::to_value(&an.coverage).unwrap_or(Value::Null);
                    return none(
                        "cobertura de código".into(),
                        outcome(c, Coverage::complete(1)),
                    );
                }
                v => return Err(format!("invalid_request: vista desconocida: {v}")),
            };
            let mut v = rpc::call(s, m, &json!({}))?;
            legacy::hexify(&mut v);
            match v {
                Value::Array(items) => {
                    let total = items.len();
                    let (pg, cov) = page(items, off, lim);
                    none(
                        format!("{view}: {} de {total}", pg.len()),
                        outcome(json!({ "view": view, "items": pg, "total": total }), cov),
                    )
                }
                other => none(
                    view.to_string(),
                    outcome(
                        json!({ "view": view, "data": other }),
                        Coverage::complete(1),
                    ),
                ),
            }
        }
        other => Err(format!("invalid_request: herramienta desconocida: {other}")),
    }
}
