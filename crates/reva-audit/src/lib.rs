//! # reva-audit — ANALIZAR TODO
//!
//! Catorce etapas de auditoría automática sobre un binario ya analizado. Cada
//! etapa produce **hallazgos** con dirección, evidencia, gravedad y confianza,
//! más hechos clave y tablas. Las etapas 1–13 son independientes y se ejecutan
//! **en paralelo**; la 14 consolida el informe y la puntuación de protección.
//!
//! El progreso se notifica con [`Event`] para que la GUI pinte los resultados
//! según llegan, sin esperar al final.

pub mod codesign;
pub mod crypto;
pub mod i18n_en;
pub mod report;
pub mod stages;
pub mod util;

use reva_analysis::Analysis;
use reva_core::i18n::{tr, Catalog, Lang};
use reva_core::Va;
use reva_macho::objc::ObjcMetadata;
use reva_macho::MachO;
use serde::Serialize;
use std::time::Instant;

/// Las 14 etapas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Format,
    Symbols,
    Classes,
    Functions,
    Strings,
    CallGraph,
    EntryPoints,
    Resources,
    Crypto,
    Network,
    Persistence,
    ControlFlow,
    Obfuscation,
    Report,
}

impl Stage {
    pub const ALL: [Stage; 14] = [
        Stage::Format,
        Stage::Symbols,
        Stage::Classes,
        Stage::Functions,
        Stage::Strings,
        Stage::CallGraph,
        Stage::EntryPoints,
        Stage::Resources,
        Stage::Crypto,
        Stage::Network,
        Stage::Persistence,
        Stage::ControlFlow,
        Stage::Obfuscation,
        Stage::Report,
    ];

    pub fn number(self) -> u8 {
        Stage::ALL
            .iter()
            .position(|s| *s == self)
            .map(|i| i as u8 + 1)
            .unwrap_or(0)
    }

    pub fn title(self) -> &'static str {
        match self {
            Stage::Format => "Formato y estructura",
            Stage::Symbols => "Símbolos y exportaciones",
            Stage::Classes => "Clases y objetos",
            Stage::Functions => "Funciones y flujo de control",
            Stage::Strings => "Strings y referencias",
            Stage::CallGraph => "Grafo de llamadas",
            Stage::EntryPoints => "Puntos de entrada",
            Stage::Resources => "Recursos y assets",
            Stage::Crypto => "Criptografía y secretos",
            Stage::Network => "Red y endpoints",
            Stage::Persistence => "Persistencia",
            Stage::ControlFlow => "Alteraciones de control",
            Stage::Obfuscation => "Detección de ofuscación",
            Stage::Report => "Informe consolidado",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Stage::Format => "format",
            Stage::Symbols => "symbols",
            Stage::Classes => "classes",
            Stage::Functions => "functions",
            Stage::Strings => "strings",
            Stage::CallGraph => "callgraph",
            Stage::EntryPoints => "entrypoints",
            Stage::Resources => "resources",
            Stage::Crypto => "crypto",
            Stage::Network => "network",
            Stage::Persistence => "persistence",
            Stage::ControlFlow => "control",
            Stage::Obfuscation => "obfuscation",
            Stage::Report => "report",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Low => tr("baja", "low"),
            Severity::Medium => tr("media", "medium"),
            Severity::High => tr("alta", "high"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::Low => tr("baja", "low"),
            Confidence::Medium => tr("media", "medium"),
            Confidence::High => tr("alta", "high"),
        }
    }
}

/// Direcciones como "0x…" en JSON (JS pierde precisión por encima de 2^53).
fn hex_va<S: serde::Serializer>(v: &Option<Va>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(a) => s.serialize_str(&format!("{a:#x}")),
        None => s.serialize_none(),
    }
}

/// Una prueba concreta de un hallazgo.
#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "hex_va")]
    pub address: Option<Va>,
    pub text: String,
}

impl Evidence {
    pub fn at(address: Va, text: impl Into<String>) -> Self {
        Evidence {
            address: Some(address),
            text: text.into(),
        }
    }
    pub fn text(text: impl Into<String>) -> Self {
        Evidence {
            address: None,
            text: text.into(),
        }
    }
}

/// Hallazgo de una etapa.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub stage: Stage,
    /// Identificador estable (`crypto.aes_sbox`, `control.ptrace`…).
    pub id: String,
    pub severity: Severity,
    pub confidence: Confidence,
    pub title: String,
    pub detail: String,
    /// Dirección principal (para navegar).
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "hex_va")]
    pub address: Option<Va>,
    pub evidence: Vec<Evidence>,
    /// Para técnicas de protección: cómo se puede deshacer o rodear en el análisis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
}

impl Finding {
    pub fn new(
        stage: Stage,
        id: &str,
        severity: Severity,
        confidence: Confidence,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Finding {
            stage,
            id: id.to_string(),
            severity,
            confidence,
            title: title.into(),
            detail: detail.into(),
            address: None,
            evidence: vec![],
            undo: None,
        }
    }

    pub fn at(mut self, va: Va) -> Self {
        self.address = Some(va);
        self
    }

    pub fn evidence(mut self, ev: Vec<Evidence>) -> Self {
        if self.address.is_none() {
            self.address = ev.iter().find_map(|e| e.address);
        }
        self.evidence = ev;
        self
    }

    pub fn undo(mut self, how: impl Into<String>) -> Self {
        self.undo = Some(how.into());
        self
    }
}

/// Celda de tabla (opcionalmente navegable).
#[derive(Debug, Clone, Serialize)]
pub struct Cell {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "hex_va")]
    pub address: Option<Va>,
}

impl Cell {
    pub fn t(text: impl Into<String>) -> Cell {
        Cell {
            text: text.into(),
            address: None,
        }
    }
    pub fn a(text: impl Into<String>, va: Va) -> Cell {
        Cell {
            text: text.into(),
            address: Some(va),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Table {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    pub fn new(title: &str, columns: &[&str]) -> Self {
        Table {
            title: title.into(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            rows: vec![],
        }
    }
}

/// Resultado de una etapa.
#[derive(Debug, Clone, Serialize)]
pub struct StageResult {
    pub stage: Stage,
    pub number: u8,
    pub title: String,
    pub elapsed_ms: f64,
    /// Hechos clave `(clave, valor)`.
    pub facts: Vec<(String, String)>,
    pub findings: Vec<Finding>,
    pub tables: Vec<Table>,
}

impl StageResult {
    pub fn new(stage: Stage) -> Self {
        StageResult {
            stage,
            number: stage.number(),
            title: stage.title().into(),
            elapsed_ms: 0.0,
            facts: vec![],
            findings: vec![],
            tables: vec![],
        }
    }

    pub fn fact(&mut self, k: &str, v: impl ToString) {
        self.facts.push((k.to_string(), v.to_string()));
    }
}

/// Puntuación de "dificultad de análisis / robustez de protección" (1–10).
#[derive(Debug, Clone, Serialize)]
pub struct Score {
    pub value: f32,
    pub reasons: Vec<(String, f32)>,
}

/// Informe completo de ANALIZAR TODO.
#[derive(Debug, Clone, Serialize)]
pub struct AuditReport {
    pub tool: String,
    pub file: String,
    pub arch: String,
    pub file_type: String,
    pub summary: Vec<String>,
    pub score: Score,
    pub stages: Vec<StageResult>,
    pub total_ms: f64,
}

impl AuditReport {
    pub fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.stages.iter().flat_map(|s| s.findings.iter())
    }

    pub fn stage(&self, st: Stage) -> Option<&StageResult> {
        self.stages.iter().find(|s| s.stage == st)
    }
}

/// Notificaciones de progreso.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Started {
        stage: Stage,
        number: u8,
        title: String,
    },
    Finished {
        stage: Stage,
        number: u8,
        elapsed_ms: f64,
        findings: usize,
    },
    Finding {
        finding: Finding,
    },
}

/// Todo lo que necesita una etapa.
pub struct Ctx<'c, 'a> {
    pub img: &'c MachO<'a>,
    pub objc: &'c ObjcMetadata,
    pub an: &'c Analysis,
    pub file: String,
    pub libs: std::sync::OnceLock<Vec<stages::LibHit>>,
}

/// Ejecuta las 14 etapas. `on` recibe los eventos (puede llamarse desde varios hilos).
pub fn run(
    img: &MachO,
    objc: &ObjcMetadata,
    an: &Analysis,
    file: &str,
    on: &(dyn Fn(Event) + Sync),
) -> AuditReport {
    let t0 = Instant::now();
    // Las etapas corren en otros hilos: el idioma se captura aquí y se aplica al emitir.
    let lang = reva_core::i18n::current();
    let ctx = Ctx {
        img,
        objc,
        an,
        file: file.to_string(),
        libs: std::sync::OnceLock::new(),
    };
    let run_stage = |st: Stage| -> StageResult {
        on(Event::Started {
            stage: st,
            number: st.number(),
            title: loc(lang, st.title()),
        });
        let t = Instant::now();
        let mut r = stages::run_stage(&ctx, st);
        r.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
        for f in &r.findings {
            on(Event::Finding {
                finding: f.localized(lang),
            });
        }
        on(Event::Finished {
            stage: st,
            number: st.number(),
            elapsed_ms: r.elapsed_ms,
            findings: r.findings.len(),
        });
        r
    };
    let parallel: Vec<Stage> = Stage::ALL
        .iter()
        .copied()
        .filter(|s| *s != Stage::Report)
        .collect();
    let mut results: Vec<StageResult> = std::thread::scope(|scope| {
        let handles: Vec<_> = parallel
            .iter()
            .map(|&st| (st, scope.spawn(move || run_stage(st))))
            .collect();
        handles
            .into_iter()
            .map(|(st, h)| {
                h.join().unwrap_or_else(|_| {
                    let mut r = StageResult::new(st);
                    r.fact("error", "la etapa falló internamente");
                    r
                })
            })
            .collect()
    });
    results.sort_by_key(|r| r.number);

    // Etapa 14: consolidación.
    on(Event::Started {
        stage: Stage::Report,
        number: 14,
        title: loc(lang, Stage::Report.title()),
    });
    let t = Instant::now();
    let (summary, score, mut consolidated) = stages::consolidate(&ctx, &results);
    consolidated.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
    on(Event::Finished {
        stage: Stage::Report,
        number: 14,
        elapsed_ms: consolidated.elapsed_ms,
        findings: 0,
    });
    results.push(consolidated);

    let mut rep = AuditReport {
        tool: format!("Reva {}", env!("CARGO_PKG_VERSION")),
        file: file.to_string(),
        arch: img.arch().to_string(),
        file_type: img.type_label(),
        summary,
        score,
        stages: results,
        total_ms: t0.elapsed().as_secs_f64() * 1000.0,
    };
    rep.localize(lang);
    rep
}

/// Catálogo de traducción del informe (español → inglés).
pub fn catalog() -> &'static Catalog {
    static C: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    C.get_or_init(|| Catalog::new(i18n_en::PAIRS))
}

fn loc(lang: Lang, s: &str) -> String {
    if lang == Lang::En {
        catalog().to_en(s)
    } else {
        s.to_string()
    }
}

impl Finding {
    /// Copia con los textos de presentación en `lang` (los datos no cambian).
    pub fn localized(&self, lang: Lang) -> Finding {
        let mut f = self.clone();
        if lang == Lang::En {
            f.title = loc(lang, &f.title);
            f.detail = loc(lang, &f.detail);
            f.undo = f.undo.map(|u| loc(lang, &u));
            for e in &mut f.evidence {
                e.text = loc(lang, &e.text);
            }
        }
        f
    }
}

impl AuditReport {
    /// Traduce la presentación del informe al idioma `lang` (no-op en español).
    pub fn localize(&mut self, lang: Lang) {
        if lang != Lang::En {
            return;
        }
        for s in &mut self.summary {
            *s = loc(lang, s);
        }
        for (w, _) in &mut self.score.reasons {
            *w = loc(lang, w);
        }
        for st in &mut self.stages {
            st.title = loc(lang, &st.title);
            for (k, v) in &mut st.facts {
                *k = loc(lang, k);
                *v = loc(lang, v);
            }
            for f in &mut st.findings {
                *f = f.localized(lang);
            }
            for t in &mut st.tables {
                t.title = loc(lang, &t.title);
                for c in &mut t.columns {
                    *c = loc(lang, c);
                }
                for row in &mut t.rows {
                    for c in row {
                        c.text = loc(lang, &c.text);
                    }
                }
            }
        }
    }
}
