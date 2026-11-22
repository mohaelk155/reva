//! Reva — app de escritorio. Comandos Tauri sobre la API pura de [`api`].
//!
//! | Comando           | Devuelve |
//! |-------------------|----------|
//! | `open_binary`     | [`api::Meta`] tras parsear y analizar el fichero |
//! | `initial_file`    | fichero pasado por línea de comandos (si lo hay) |
//! | `get_notes` / `set_notes` | notas libres del binario (persisten en SQLite) |
//! | `initial_diff`    | segundo fichero de la línea de comandos: se compara con el primero |
//! | `get_meta`        | [`api::Meta`] del binario abierto |
//! | `get_tree`        | segmentos, clases/categorías con métodos e IMP, imports, categorías de strings |
//! | `list_functions`  | página de funciones (filtro, offset, límite) |
//! | `function_view`   | desensamblado anotado de la función que contiene una dirección |
//! | `linear_view`     | N instrucciones lineales |
//! | `list_strings`    | página de strings (filtro, categoría) con nº de xrefs |
//! | `get_xrefs`       | referencias hacia/desde una dirección |
//! | `inspect`         | todo sobre una dirección (inspector) |
//! | `search`          | búsqueda global |
//! | `resolve`         | nombre/dirección → dirección (Ctrl+G) |
//! | `rename`          | renombrar (N) |
//! | `set_comment`     | comentario (;) |
//! | `export_analysis` | exportar a md/txt/json/html |
//! | `analyze_all`     | ANALIZAR TODO: 14 etapas; emite `audit://event` con el progreso |
//! | `get_audit`       | último informe de ANALIZAR TODO (si lo hay) |
//! | `export_audit`    | guarda el informe en md/html/json/txt |
//! | `get_cfg`         | CFG colocado de la función que contiene una dirección |
//! | `get_callgraph`   | grafo de llamadas: centrado, de una clase o caminos A → B |
//! | `emulate`         | emula una función (o la llamada de un sitio) en ARM64 |
//! | `diff_open`       | abre una segunda versión y la compara con la actual |
//! | `diff_get`        | último diff (si lo hay) |
//! | `diff_function`   | una función lado a lado (A y/o B) |
//! | `diff_export`     | guarda el diff en md/html/json/txt |
//! | `diff_close`      | cierra la segunda versión |
//! | `py_info`         | arranca (si hace falta) Python y devuelve versión/intérprete |
//! | `py_exec`         | ejecuta código de la consola; salida por `py://out`, saltos por `py://jump` |
//! | `py_run_file`     | ejecuta un script `.py` |
//! | `py_stop`         | detiene el script en curso (mata el proceso Python) |

pub mod api;
pub mod graph;
pub mod session;

use session::Session;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tauri::{AppHandle, Emitter, Manager, State};

/// Estado global: la sesión abierta (si la hay).
#[derive(Default)]
pub struct AppState {
    /// RwLock: ANALIZAR TODO lee la sesión en segundo plano sin bloquear la navegación.
    session: RwLock<Option<Session>>,
    initial: Mutex<Option<String>>,
    initial_diff: Mutex<Option<String>>,
    /// Base de datos de nombres/comentarios/notas (se abre la primera vez).
    db: std::sync::OnceLock<Option<Arc<reva_db::Db>>>,
    audit: Mutex<Option<Arc<reva_audit::AuditReport>>>,
    auditing: AtomicBool,
    py: Mutex<Option<reva_engine::script::PyHost>>,
    /// Segunda versión abierta para comparar.
    diff: Mutex<Option<DiffState>>,
    py_kill: Mutex<Option<Arc<Mutex<std::process::Child>>>>,
    /// Laboratorio: servidor MCP en proceso (todas las herramientas de Reva).
    lab: Arc<Mutex<Option<reva_mcp::server::Server>>>,
}

type R<T> = Result<T, String>;

/// Mensaje de error en el idioma de la UI.
fn loc_err(e: String) -> String {
    reva_core::i18n::messages().localize(&e)
}

fn with<T>(st: &State<'_, AppState>, f: impl FnOnce(&Session) -> R<T>) -> R<T> {
    let g = st
        .session
        .read()
        .map_err(|_| loc_err("estado bloqueado".to_string()))?;
    let s = g
        .as_ref()
        .ok_or_else(|| loc_err("no hay ningún binario abierto".to_string()))?;
    f(s).map_err(loc_err)
}

fn with_mut<T>(st: &State<'_, AppState>, f: impl FnOnce(&mut Session) -> R<T>) -> R<T> {
    let mut g = st
        .session
        .write()
        .map_err(|_| "estado bloqueado".to_string())?;
    let s = g
        .as_mut()
        .ok_or_else(|| loc_err("no hay ningún binario abierto".to_string()))?;
    f(s).map_err(loc_err)
}

/// Idioma de la UI: la app lo envía al arrancar y cada vez que cambia.
#[tauri::command]
async fn set_lang(lang: String) -> R<String> {
    let l = reva_core::i18n::Lang::parse(&lang).unwrap_or_default();
    reva_core::i18n::set_global(l);
    Ok(l.code().into())
}

#[tauri::command]
async fn open_binary(
    state: State<'_, AppState>,
    path: String,
    arch: Option<String>,
) -> R<api::Meta> {
    let p = PathBuf::from(&path);
    let db = state.db.get_or_init(Session::default_db).clone();
    let session = tauri::async_runtime::spawn_blocking(move || {
        Session::open_persistent(&p, arch.as_deref(), db)
    })
    .await
    .map_err(|e| e.to_string())??;
    let meta = api::meta(&session);
    *state
        .session
        .write()
        .map_err(|_| "estado bloqueado".to_string())? = Some(session);
    if let Ok(mut a) = state.audit.lock() {
        *a = None;
    }
    if let Ok(mut d) = state.diff.lock() {
        *d = None;
    }
    // Consola Python limpia para el binario nuevo (si no hay un script en marcha).
    if let Ok(mut p) = state.py.try_lock() {
        *p = None;
    }
    Ok(meta)
}

#[derive(serde::Serialize)]
struct Mark {
    addr: String,
    text: String,
    place: String,
}

#[derive(serde::Serialize)]
struct Marks {
    comments: Vec<Mark>,
    names: Vec<Mark>,
    db: Option<String>,
    db_error: Option<String>,
    sha256: String,
}

/// Comentarios y renombres del usuario en este binario (para la pestaña Notas).
#[tauri::command]
async fn user_marks(state: State<'_, AppState>) -> R<Marks> {
    with(&state, |s| {
        let a = &s.p().an;
        let mut comments: Vec<Mark> = s
            .comments
            .iter()
            .map(|(va, t)| Mark {
                addr: api::hx(*va),
                text: t.clone(),
                place: a.describe(*va),
            })
            .collect();
        comments.sort_by(|x, y| x.addr.len().cmp(&y.addr.len()).then(x.addr.cmp(&y.addr)));
        let names = match &s.db {
            Some(db) => db
                .names(&s.key)?
                .into_iter()
                .map(|(va, n)| Mark {
                    addr: api::hx(va),
                    text: n,
                    place: String::new(),
                })
                .collect(),
            None => vec![],
        };
        Ok(Marks {
            comments,
            names,
            db: s.db.as_ref().map(|d| d.path.display().to_string()),
            db_error: s.db_error.clone(),
            sha256: s.key.sha256.clone(),
        })
    })
}

#[tauri::command]
async fn emulate(
    app: AppHandle,
    addr: String,
    args: Vec<String>,
    call_site: bool,
    max_steps: Option<u64>,
) -> R<serde_json::Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let g = st.session.read().map_err(|_| "estado bloqueado".to_string())?;
        let s = g.as_ref().ok_or("no hay ningún binario abierto")?;
        let ea = api::parse_addr(&addr)?;
        let p = serde_json::json!({ "ea": ea, "args": args, "max_steps": max_steps.unwrap_or(2_000_000) });
        reva_engine::rpc::call(s, if call_site { "emulate_call" } else { "emulate" }, &p)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_notes(state: State<'_, AppState>) -> R<String> {
    with(&state, |s| Ok(s.notes()))
}

#[tauri::command]
async fn set_notes(state: State<'_, AppState>, text: String) -> R<()> {
    with_mut(&state, |s| s.set_notes(&text))
}

#[tauri::command]
async fn initial_diff(state: State<'_, AppState>) -> R<Option<String>> {
    Ok(state
        .initial_diff
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?
        .take())
}

#[tauri::command]
async fn initial_file(state: State<'_, AppState>) -> R<Option<String>> {
    Ok(state
        .initial
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?
        .take())
}

#[tauri::command]
async fn get_meta(state: State<'_, AppState>) -> R<api::Meta> {
    with(&state, |s| Ok(api::meta(s)))
}

#[tauri::command]
async fn get_tree(state: State<'_, AppState>) -> R<api::Tree> {
    with(&state, |s| Ok(api::tree(s)))
}

#[tauri::command]
async fn list_functions(
    state: State<'_, AppState>,
    filter: Option<String>,
    offset: usize,
    limit: usize,
) -> R<api::Page<api::FnRow>> {
    with(&state, |s| {
        Ok(api::list_functions(s, filter.as_deref(), offset, limit))
    })
}

#[tauri::command]
async fn decompile(state: State<'_, AppState>, addr: String) -> R<api::PseudoDto> {
    with(&state, |s| {
        let va = api::parse_addr(&addr)?;
        api::decompile(s, va)
    })
}

#[tauri::command]
async fn get_swift(state: State<'_, AppState>) -> R<api::SwiftDto> {
    with(&state, |s| Ok(api::swift(s)))
}

#[tauri::command]
async fn function_view(state: State<'_, AppState>, addr: String) -> R<api::FnView> {
    with(&state, |s| api::function_view(s, &addr))
}

#[tauri::command]
async fn get_cfg(
    state: State<'_, AppState>,
    addr: String,
    metrics: graph::Metrics,
) -> R<graph::CfgView> {
    with(&state, |s| graph::cfg(s, &addr, metrics))
}

#[tauri::command]
async fn get_callgraph(
    state: State<'_, AppState>,
    request: graph::CgRequest,
) -> R<graph::CallGraphView> {
    with(&state, |s| graph::callgraph(s, &request))
}

#[tauri::command]
async fn linear_view(
    state: State<'_, AppState>,
    addr: String,
    count: usize,
) -> R<Vec<api::LineDto>> {
    with(&state, |s| api::linear_view(s, &addr, count))
}

#[tauri::command]
async fn list_strings(
    state: State<'_, AppState>,
    filter: Option<String>,
    category: Option<String>,
    offset: usize,
    limit: usize,
) -> R<api::Page<api::StrRow>> {
    with(&state, |s| {
        api::list_strings(s, filter.as_deref(), category.as_deref(), offset, limit)
    })
}

#[tauri::command]
async fn get_xrefs(state: State<'_, AppState>, addr: String) -> R<api::Xrefs> {
    with(&state, |s| api::xrefs(s, &addr))
}

#[tauri::command]
async fn inspect(state: State<'_, AppState>, addr: String) -> R<api::Inspect> {
    with(&state, |s| api::inspect(s, &addr))
}

#[tauri::command]
async fn search(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> R<Vec<api::Hit>> {
    with(&state, |s| Ok(api::search(s, &query, limit.unwrap_or(100))))
}

#[tauri::command]
async fn resolve(state: State<'_, AppState>, query: String) -> R<String> {
    with(&state, |s| api::resolve(s, &query))
}

#[tauri::command]
async fn rename(state: State<'_, AppState>, addr: String, name: String) -> R<()> {
    let va = api::parse_addr(&addr)?;
    with_mut(&state, |s| {
        s.rename(va, &name);
        Ok(())
    })
}

#[tauri::command]
async fn set_comment(state: State<'_, AppState>, addr: String, text: String) -> R<()> {
    let va = api::parse_addr(&addr)?;
    with_mut(&state, |s| {
        s.set_comment(va, &text);
        Ok(())
    })
}

#[tauri::command]
async fn export_analysis(
    state: State<'_, AppState>,
    request: api::ExportRequest,
) -> R<api::ExportResult> {
    with(&state, |s| api::export(s, &request))
}

struct DiffState {
    other: Session,
    result: Arc<reva_diff::DiffResult>,
}

fn sides<'s>(a: &'s Session, b: &'s Session) -> (reva_diff::Side<'s, 's>, reva_diff::Side<'s, 's>) {
    let (pa, pb) = (a.p(), b.p());
    (
        reva_diff::Side {
            img: &pa.img,
            objc: &pa.objc,
            an: &pa.an,
            file: a.file_name.clone(),
        },
        reva_diff::Side {
            img: &pb.img,
            objc: &pb.objc,
            an: &pb.an,
            file: b.file_name.clone(),
        },
    )
}

#[tauri::command]
async fn diff_open(app: AppHandle, path: String) -> R<Arc<reva_diff::DiffResult>> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let other = Session::open(std::path::Path::new(&path), None)?;
        let g = st
            .session
            .read()
            .map_err(|_| "estado bloqueado".to_string())?;
        let cur = g.as_ref().ok_or("abre primero la versión antigua")?;
        let (a, b) = sides(cur, &other);
        let result = Arc::new(reva_diff::diff(&a, &b));
        drop(g);
        *st.diff.lock().map_err(|_| "estado bloqueado".to_string())? = Some(DiffState {
            other,
            result: result.clone(),
        });
        Ok(localized_diff(&result))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn diff_get(state: State<'_, AppState>) -> R<Option<Arc<reva_diff::DiffResult>>> {
    Ok(state
        .diff
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?
        .as_ref()
        .map(|d| localized_diff(&d.result)))
}

/// Los títulos de claves/secretos vienen de la auditoría (en español): se traducen.
fn localized_diff(r: &Arc<reva_diff::DiffResult>) -> Arc<reva_diff::DiffResult> {
    if reva_core::i18n::current() == reva_core::i18n::Lang::Es {
        return r.clone();
    }
    let mut c = (**r).clone();
    for x in &mut c.secrets {
        x.title = reva_audit::catalog().to_en(&x.title);
        x.evidence = reva_audit::catalog().to_en(&x.evidence);
    }
    Arc::new(c)
}

#[tauri::command]
async fn diff_close(state: State<'_, AppState>) -> R<()> {
    *state
        .diff
        .lock()
        .map_err(|_| "estado bloqueado".to_string())? = None;
    Ok(())
}

#[tauri::command]
async fn diff_function(
    state: State<'_, AppState>,
    a: Option<String>,
    b: Option<String>,
) -> R<reva_diff::SideBySide> {
    let d = state
        .diff
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?;
    let d = d.as_ref().ok_or("no hay ningún diff abierto")?;
    let g = state
        .session
        .read()
        .map_err(|_| "estado bloqueado".to_string())?;
    let cur = g.as_ref().ok_or("no hay ningún binario abierto")?;
    let (sa, sb) = sides(cur, &d.other);
    let pa = a.as_deref().map(api::parse_addr).transpose()?;
    let pb = b.as_deref().map(api::parse_addr).transpose()?;
    match (pa, pb) {
        (Some(x), Some(y)) => reva_diff::side_by_side(&sa, x, &sb, y),
        (Some(x), None) => reva_diff::one_side(&sa, x, false),
        (None, Some(y)) => reva_diff::one_side(&sb, y, true),
        (None, None) => None,
    }
    .ok_or_else(|| "la dirección no pertenece a ninguna función".to_string())
}

#[tauri::command]
async fn diff_export(state: State<'_, AppState>, format: String, path: String) -> R<String> {
    let r = state
        .diff
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?
        .as_ref()
        .map(|d| d.result.clone())
        .ok_or("no hay ningún diff abierto")?;
    let text = reva_diff::render(&r, &format)?;
    std::fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
    Ok(path)
}

/// Libera el indicador "auditando" pase lo que pase.
struct AuditGuard<'a>(&'a AtomicBool);
impl Drop for AuditGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn analyze_all(app: AppHandle) -> R<Arc<reva_audit::AuditReport>> {
    {
        let st = app.state::<AppState>();
        if st.auditing.swap(true, Ordering::SeqCst) {
            return Err("ANALIZAR TODO ya está en marcha".into());
        }
    }
    let handle = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || -> R<reva_audit::AuditReport> {
        let st = handle.state::<AppState>();
        let _guard = AuditGuard(&st.auditing);
        let g = st
            .session
            .read()
            .map_err(|_| "estado bloqueado".to_string())?;
        let s = g.as_ref().ok_or("no hay ningún binario abierto")?;
        let p = s.p();
        // El informe se guarda en español (canónico) y se traduce al pedirlo;
        // los eventos en vivo salen ya en el idioma de la UI.
        let ui = reva_core::i18n::current();
        let emit = |e: reva_audit::Event| {
            let e = match e {
                reva_audit::Event::Finding { finding } => reva_audit::Event::Finding {
                    finding: finding.localized(ui),
                },
                reva_audit::Event::Started {
                    stage,
                    number,
                    title,
                } => reva_audit::Event::Started {
                    stage,
                    number,
                    title: if ui == reva_core::i18n::Lang::En {
                        reva_audit::catalog().to_en(&title)
                    } else {
                        title
                    },
                },
                other => other,
            };
            let _ = handle.emit("audit://event", &e);
        };
        Ok(reva_core::i18n::with_lang(
            reva_core::i18n::Lang::Es,
            || reva_audit::run(&p.img, &p.objc, &p.an, &s.file_name, &emit),
        ))
    })
    .await;
    let report = match res {
        Ok(r) => Arc::new(r?),
        Err(e) => {
            app.state::<AppState>()
                .auditing
                .store(false, Ordering::SeqCst);
            return Err(e.to_string());
        }
    };
    if let Ok(mut a) = app.state::<AppState>().audit.lock() {
        *a = Some(report.clone());
    }
    Ok(localized_report(&report))
}

/// Copia del informe en el idioma vigente de la UI.
fn localized_report(r: &Arc<reva_audit::AuditReport>) -> Arc<reva_audit::AuditReport> {
    let lang = reva_core::i18n::current();
    if lang == reva_core::i18n::Lang::Es {
        return r.clone();
    }
    let mut c = (**r).clone();
    c.localize(lang);
    Arc::new(c)
}

#[tauri::command]
async fn get_audit(state: State<'_, AppState>) -> R<Option<Arc<reva_audit::AuditReport>>> {
    Ok(state
        .audit
        .lock()
        .map_err(|_| loc_err("estado bloqueado".to_string()))?
        .as_ref()
        .map(localized_report))
}

#[tauri::command]
async fn export_audit(state: State<'_, AppState>, format: String, path: String) -> R<String> {
    let report = state
        .audit
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?
        .as_ref()
        .map(localized_report)
        .ok_or_else(|| loc_err("primero pulsa ANALIZAR TODO".to_string()))?;
    let lang = reva_core::i18n::current();
    let f = reva_audit::report::Format::parse(&format)
        .ok_or_else(|| format!("formato desconocido: {format}"))?;
    tauri::async_runtime::spawn_blocking(move || -> R<String> {
        let file = std::fs::File::create(&path).map_err(|e| format!("{path}: {e}"))?;
        let mut w = std::io::BufWriter::new(file);
        reva_core::i18n::with_lang(lang, || reva_audit::report::render(&report, f, &mut w))
            .map_err(|e| e.to_string())?;
        std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
        Ok(path)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
struct PyInfo {
    python: String,
    version: String,
}

#[derive(Clone, serde::Serialize)]
struct PyOut {
    text: String,
    err: bool,
}

fn py_host(st: &AppState) -> R<std::sync::MutexGuard<'_, Option<reva_engine::script::PyHost>>> {
    let mut g = st.py.lock().map_err(|_| "Python ocupado".to_string())?;
    if !g.as_ref().is_some_and(|h| h.is_alive()) {
        let h = reva_engine::script::PyHost::start()?;
        if let Ok(mut k) = st.py_kill.lock() {
            *k = Some(h.killer());
        }
        *g = Some(h);
    }
    Ok(g)
}

#[tauri::command]
async fn py_info(app: AppHandle) -> R<PyInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let g = py_host(&st)?;
        let h = g.as_ref().ok_or("sin Python")?;
        Ok(PyInfo {
            python: h.python.clone(),
            version: h.version.clone(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ejecuta un trabajo Python. La sesión se bloquea solo durante cada llamada al
/// motor, así la interfaz sigue respondiendo mientras corre el script.
fn py_job(
    app: &AppHandle,
    here: Option<String>,
    job: reva_engine::script::Job<'_>,
) -> R<reva_engine::script::ExecResult> {
    let st = app.state::<AppState>();
    if st
        .session
        .read()
        .map_err(|_| "estado bloqueado".to_string())?
        .is_none()
    {
        return Err("abre un binario primero".into());
    }
    let mut g = py_host(&st)?;
    let host = g.as_mut().ok_or("sin Python")?;
    let here_va = here.as_deref().and_then(|h| api::parse_addr(h).ok());
    let mut dispatch = |m: &str, p: &serde_json::Value| -> R<serde_json::Value> {
        match m {
            "jump" => {
                let ea = p
                    .get("ea")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or("jump: dirección inválida")?;
                let _ = app.emit("py://jump", api::hx(ea));
                Ok(serde_json::Value::Bool(true))
            }
            "here" => Ok(serde_json::json!(here_va)),
            _ if reva_engine::rpc::is_mutation(m) => {
                let mut w = st
                    .session
                    .write()
                    .map_err(|_| "estado bloqueado".to_string())?;
                let s = w.as_mut().ok_or("no hay ningún binario abierto")?;
                reva_engine::rpc::call_mut(s, m, p)
            }
            _ => {
                let r = st
                    .session
                    .read()
                    .map_err(|_| "estado bloqueado".to_string())?;
                let s = r.as_ref().ok_or("no hay ningún binario abierto")?;
                reva_engine::rpc::call(s, m, p)
            }
        }
    };
    // Salida agrupada (cada 40 ms o 16 KB) para no inundar la interfaz de eventos.
    let mut buf = String::new();
    let mut buf_err = false;
    let mut last = std::time::Instant::now();
    let mut output = |t: &str, err: bool| {
        if err != buf_err && !buf.is_empty() {
            let _ = app.emit(
                "py://out",
                PyOut {
                    text: std::mem::take(&mut buf),
                    err: buf_err,
                },
            );
        }
        buf_err = err;
        buf.push_str(t);
        if buf.len() > 16 * 1024 || last.elapsed().as_millis() > 40 {
            let _ = app.emit(
                "py://out",
                PyOut {
                    text: std::mem::take(&mut buf),
                    err: buf_err,
                },
            );
            last = std::time::Instant::now();
        }
    };
    let r = host.exec(job, &mut dispatch, &mut output);
    if !buf.is_empty() {
        let _ = app.emit(
            "py://out",
            PyOut {
                text: buf,
                err: buf_err,
            },
        );
    }
    if r.is_err() {
        *g = None; // el proceso murió (o se detuvo): se rearranca en la próxima ejecución
    }
    r
}

#[tauri::command]
async fn py_exec(
    app: AppHandle,
    code: String,
    here: Option<String>,
) -> R<reva_engine::script::ExecResult> {
    tauri::async_runtime::spawn_blocking(move || {
        py_job(&app, here, reva_engine::script::Job::Repl { code: &code })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn py_run_file(
    app: AppHandle,
    path: String,
    here: Option<String>,
) -> R<reva_engine::script::ExecResult> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = PathBuf::from(&path);
        py_job(
            &app,
            here,
            reva_engine::script::Job::File {
                path: &p,
                args: &[],
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn py_stop(state: State<'_, AppState>) -> R<()> {
    if let Some(k) = state
        .py_kill
        .lock()
        .map_err(|_| "estado bloqueado".to_string())?
        .as_ref()
    {
        if let Ok(mut c) = k.lock() {
            let _ = c.kill();
        }
    }
    Ok(())
}

fn lab_lang() -> reva_core::i18n::Lang {
    if reva_core::i18n::is_en() {
        reva_core::i18n::Lang::En
    } else {
        reva_core::i18n::Lang::Es
    }
}

/// Herramientas del laboratorio (las mismas que el servidor MCP).
#[tauri::command]
async fn lab_tools(state: State<'_, AppState>) -> R<serde_json::Value> {
    let mut g = state.lab.lock().map_err(|_| "estado bloqueado".to_string())?;
    let lang = lab_lang();
    let srv = g.get_or_insert_with(|| reva_mcp::server::Server::new(lang));
    srv.lang = lang;
    Ok(serde_json::json!({ "tools": srv.tools_list(), "workflows": reva_mcp::prompts::workflows(lang == reva_core::i18n::Lang::En, None) }))
}

/// Ejecuta una herramienta del laboratorio en segundo plano.
#[tauri::command]
async fn lab_call(state: State<'_, AppState>, name: String, args: serde_json::Value) -> R<serde_json::Value> {
    let lab = state.lab.clone();
    let lang = lab_lang();
    tauri::async_runtime::spawn_blocking(move || {
        let mut g = lab.lock().map_err(|_| "estado bloqueado".to_string())?;
        let srv = g.get_or_insert_with(|| reva_mcp::server::Server::new(lang));
        srv.lang = lang;
        Ok(srv.call(&name, &args))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Punto de entrada de la app.
pub fn run() {
    let state = AppState::default();
    // `reva-desktop binario [versión_nueva]`
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .collect();
    if let Some(arg) = args.first() {
        if let Ok(mut g) = state.initial.lock() {
            *g = Some(arg.clone());
        }
    }
    if let Some(arg) = args.get(1) {
        if let Ok(mut g) = state.initial_diff.lock() {
            *g = Some(arg.clone());
        }
    }
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            open_binary,
            set_lang,
            get_swift,
            decompile,
            initial_file,
            initial_diff,
            emulate,
            get_notes,
            set_notes,
            user_marks,
            get_meta,
            get_tree,
            list_functions,
            function_view,
            linear_view,
            list_strings,
            get_xrefs,
            inspect,
            search,
            resolve,
            rename,
            set_comment,
            export_analysis,
            analyze_all,
            get_audit,
            export_audit,
            get_cfg,
            get_callgraph,
            diff_open,
            diff_get,
            diff_close,
            diff_function,
            diff_export,
            py_info,
            py_exec,
            py_run_file,
            py_stop,
            lab_tools,
            lab_call
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("Reva: error al iniciar la app: {e}");
        std::process::exit(1);
    }
}
