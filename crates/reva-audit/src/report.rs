//! Informe consolidado: Markdown, HTML autocontenido, JSON y texto.
//! (Para PDF: abre el HTML y usa "Imprimir → Guardar como PDF"; la hoja de
//! estilos incluye reglas de impresión.)

use crate::{AuditReport, Cell, Finding, Severity, Table};
use reva_core::i18n::tr;
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Markdown,
    Html,
    Json,
    Txt,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        Some(match s.to_ascii_lowercase().as_str() {
            "md" | "markdown" => Format::Markdown,
            "html" | "htm" => Format::Html,
            "json" => Format::Json,
            "txt" | "text" => Format::Txt,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Markdown => "md",
            Format::Html => "html",
            Format::Json => "json",
            Format::Txt => "txt",
        }
    }
}

pub fn render(r: &AuditReport, f: Format, w: &mut dyn Write) -> io::Result<()> {
    match f {
        Format::Markdown => markdown(r, w),
        Format::Html => html(r, w),
        Format::Json => {
            serde_json::to_writer_pretty(&mut *w, r).map_err(io::Error::other)?;
            writeln!(w)
        }
        Format::Txt => txt(r, w),
    }
}

fn sev_icon(s: Severity) -> &'static str {
    match s {
        Severity::High => "🔴",
        Severity::Medium => "🟠",
        Severity::Low => "🟡",
        Severity::Info => "🔵",
    }
}

fn cell_text(c: &Cell) -> String {
    match c.address {
        Some(a) if !c.text.contains(&format!("{a:#x}")) => format!("{} ({a:#x})", c.text),
        _ => c.text.clone(),
    }
}

fn md_esc(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', "⏎").replace('`', "'")
}

fn sorted(fs: &[Finding]) -> Vec<&Finding> {
    let mut v: Vec<&Finding> = fs.iter().collect();
    v.sort_by_key(|f| (std::cmp::Reverse(f.severity), f.title.clone()));
    v
}

// ------------------------------------------------------------------ Markdown

fn md_table(t: &Table, w: &mut dyn Write) -> io::Result<()> {
    writeln!(w, "\n**{}**\n", t.title)?;
    writeln!(w, "| {} |", t.columns.join(" | "))?;
    writeln!(
        w,
        "|{}|",
        t.columns
            .iter()
            .map(|_| "---")
            .collect::<Vec<_>>()
            .join("|")
    )?;
    for row in t.rows.iter().take(300) {
        writeln!(
            w,
            "| {} |",
            row.iter()
                .map(|c| md_esc(&cell_text(c)))
                .collect::<Vec<_>>()
                .join(" | ")
        )?;
    }
    if t.rows.len() > 300 {
        writeln!(
            w,
            "\n_… {} {}_",
            t.rows.len() - 300,
            tr("filas más (ver JSON)", "more rows (see JSON)")
        )?;
    }
    Ok(())
}

fn markdown(r: &AuditReport, w: &mut dyn Write) -> io::Result<()> {
    writeln!(
        w,
        "# {} · {}\n",
        tr("Informe de análisis", "Analysis report"),
        r.file
    )?;
    writeln!(
        w,
        "{} · {} · {} · {} {} · {:.0} ms\n",
        r.tool,
        r.arch,
        r.file_type,
        r.findings().count(),
        tr("hallazgos", "findings"),
        r.total_ms
    )?;
    writeln!(w, "## {}\n", tr("Resumen ejecutivo", "Executive summary"))?;
    for s in &r.summary {
        writeln!(w, "- {s}")?;
    }
    writeln!(
        w,
        "\n## {}: **{:.1}/10**\n",
        tr(
            "Puntuación de dificultad de análisis",
            "Analysis difficulty score"
        ),
        r.score.value
    )?;
    if r.score.reasons.is_empty() {
        writeln!(
            w,
            "{}",
            tr("Sin protecciones relevantes.", "No relevant protections.")
        )?;
    }
    for (why, pts) in &r.score.reasons {
        writeln!(w, "- +{pts:.1} {why}")?;
    }
    writeln!(
        w,
        "\n## {}\n\n| # | {} | {} | {} |\n|---:|---|---:|---:|",
        tr("Etapas", "Stages"),
        tr("Etapa", "Stage"),
        tr("Hallazgos", "Findings"),
        tr("Tiempo", "Time")
    )?;
    for s in &r.stages {
        writeln!(
            w,
            "| {} | [{}](#etapa-{}) | {} | {:.1} ms |",
            s.number,
            s.title,
            s.number,
            s.findings.len(),
            s.elapsed_ms
        )?;
    }
    for s in &r.stages {
        writeln!(
            w,
            "\n<a id=\"etapa-{}\"></a>\n## {}. {}\n",
            s.number, s.number, s.title
        )?;
        if !s.facts.is_empty() {
            writeln!(w, "| | |\n|---|---|")?;
            for (k, v) in &s.facts {
                writeln!(w, "| {} | {} |", md_esc(k), md_esc(v))?;
            }
        }
        for f in sorted(&s.findings) {
            writeln!(w, "\n### {} {} \n", sev_icon(f.severity), md_esc(&f.title))?;
            writeln!(
                w,
                "_{} {} · {} {}{}_\n",
                tr("Gravedad", "Severity"),
                f.severity.label(),
                tr("confianza", "confidence"),
                f.confidence.label(),
                f.address
                    .map(|a| format!(" · `{a:#x}`"))
                    .unwrap_or_default()
            )?;
            writeln!(w, "{}", f.detail)?;
            if !f.evidence.is_empty() {
                writeln!(w)?;
                for e in &f.evidence {
                    match e.address {
                        Some(a) => writeln!(w, "- `{a:#x}` {}", md_esc(&e.text))?,
                        None => writeln!(w, "- {}", md_esc(&e.text))?,
                    }
                }
            }
            if let Some(u) = &f.undo {
                writeln!(
                    w,
                    "\n> **{}:** {u}",
                    tr("Cómo deshacerlo / rodearlo", "How to undo / bypass it")
                )?;
            }
        }
        for t in &s.tables {
            md_table(t, w)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ Texto

fn txt(r: &AuditReport, w: &mut dyn Write) -> io::Result<()> {
    writeln!(
        w,
        "{} · {} ({} · {}) · {:.0} ms",
        tr("INFORME", "REPORT"),
        r.file,
        r.arch,
        r.file_type,
        r.total_ms
    )?;
    writeln!(
        w,
        "{}: {:.1}/10",
        tr("Dificultad de análisis", "Analysis difficulty"),
        r.score.value
    )?;
    for s in &r.summary {
        writeln!(w, "  • {s}")?;
    }
    for s in &r.stages {
        writeln!(
            w,
            "\n[{:>2}] {} — {} {} ({:.1} ms)",
            s.number,
            s.title,
            s.findings.len(),
            tr("hallazgos", "findings"),
            s.elapsed_ms
        )?;
        for (k, v) in &s.facts {
            writeln!(w, "     {k}: {v}")?;
        }
        for f in sorted(&s.findings) {
            writeln!(
                w,
                "   {:<5} {}{}",
                f.severity.label().to_uppercase(),
                f.title,
                f.address.map(|a| format!("  @ {a:#x}")).unwrap_or_default()
            )?;
            for e in f.evidence.iter().take(6) {
                writeln!(
                    w,
                    "           · {}{}",
                    e.address.map(|a| format!("{a:#x} ")).unwrap_or_default(),
                    e.text
                )?;
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ HTML

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

const CSS: &str = r#"
:root{--bg:#0f1115;--panel:#161a22;--fg:#d6dbe4;--mut:#7d8697;--acc:#5aa2ff;--bd:#252b37;--hi:#ff6b6b;--me:#f0a35e;--lo:#e8d07d;--in:#6cb6ff}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:14px/1.5 -apple-system,Segoe UI,Roboto,sans-serif}
main{max-width:1180px;margin:0 auto;padding:28px}
h1{font-size:22px;margin:0 0 4px}h2{font-size:18px;border-bottom:1px solid var(--bd);padding-bottom:6px;margin-top:36px}
.meta{color:var(--mut);font-size:13px}code,.mono{font:12.5px ui-monospace,Menlo,Consolas,monospace}
.score{display:flex;gap:24px;align-items:center;background:var(--panel);border:1px solid var(--bd);border-radius:12px;padding:16px 20px;margin:18px 0}
.big{font-size:44px;font-weight:700;color:var(--acc)}
.sum li{margin:4px 0}
table{border-collapse:collapse;margin:10px 0;font-size:13px;width:100%}td,th{border:1px solid var(--bd);padding:4px 8px;text-align:left;vertical-align:top}th{background:var(--panel)}
.f{border:1px solid var(--bd);border-left:4px solid var(--in);border-radius:8px;padding:10px 14px;margin:10px 0;background:#12151b}
.f.high{border-left-color:var(--hi)}.f.medium{border-left-color:var(--me)}.f.low{border-left-color:var(--lo)}
.f h4{margin:0 0 4px;font-size:14.5px}.tag{display:inline-block;font-size:11px;padding:0 6px;border-radius:4px;background:#232a38;margin-right:4px}
.undo{margin-top:6px;padding:6px 10px;background:#122019;border-radius:6px;font-size:13px}
.ev{margin:6px 0 0 0;padding-left:18px;font-size:12.5px}.ev code{color:var(--acc)}
nav.toc a{color:var(--acc);text-decoration:none;margin-right:12px;font-size:13px}
@media print{body{background:#fff;color:#000}.f,.score,th{background:#fff}main{max-width:none}}
"#;

fn html_table(t: &Table, w: &mut dyn Write) -> io::Result<()> {
    writeln!(
        w,
        "<h3>{}</h3><table><tr>{}</tr>",
        esc(&t.title),
        t.columns
            .iter()
            .map(|c| format!("<th>{}</th>", esc(c)))
            .collect::<String>()
    )?;
    for row in t.rows.iter().take(500) {
        write!(w, "<tr>")?;
        for c in row {
            match c.address {
                Some(a) => write!(
                    w,
                    "<td>{} <span class=\"meta mono\">{a:#x}</span></td>",
                    esc(&c.text)
                )?,
                None => write!(w, "<td>{}</td>", esc(&c.text))?,
            }
        }
        writeln!(w, "</tr>")?;
    }
    writeln!(w, "</table>")
}

fn html(r: &AuditReport, w: &mut dyn Write) -> io::Result<()> {
    writeln!(w, "<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{} · {}</title><style>{CSS}</style></head><body><main>", reva_core::i18n::current().code(), tr("Informe", "Report"), esc(&r.file))?;
    writeln!(
        w,
        "<h1>{} · {}</h1><div class=\"meta\">{} · {} · {} · {} {} · {:.0} ms</div>",
        tr("Informe de análisis", "Analysis report"),
        esc(&r.file),
        esc(&r.tool),
        esc(&r.arch),
        esc(&r.file_type),
        r.findings().count(),
        tr("hallazgos", "findings"),
        r.total_ms
    )?;
    writeln!(w, "<div class=\"score\"><div class=\"big\">{:.1}<span class=\"meta\">/10</span></div><div><b>{}</b><div class=\"meta\">{}</div></div></div>", r.score.value, tr("Dificultad de análisis", "Analysis difficulty"), esc(&if r.score.reasons.is_empty() { tr("Sin protecciones relevantes", "No relevant protections").to_string() } else { r.score.reasons.iter().map(|(w, p)| format!("+{p:.1} {w}")).collect::<Vec<_>>().join(" · ") }))?;
    writeln!(
        w,
        "<h2>{}</h2><ul class=\"sum\">{}</ul>",
        tr("Resumen ejecutivo", "Executive summary"),
        r.summary
            .iter()
            .map(|s| format!("<li>{}</li>", esc(s)))
            .collect::<String>()
    )?;
    writeln!(
        w,
        "<nav class=\"toc\">{}</nav>",
        r.stages
            .iter()
            .map(|s| format!(
                "<a href=\"#e{}\">{}. {} ({})</a>",
                s.number,
                s.number,
                esc(&s.title),
                s.findings.len()
            ))
            .collect::<String>()
    )?;
    for s in &r.stages {
        writeln!(
            w,
            "<h2 id=\"e{}\">{}. {} <span class=\"meta\">· {:.1} ms</span></h2>",
            s.number,
            s.number,
            esc(&s.title),
            s.elapsed_ms
        )?;
        if !s.facts.is_empty() {
            writeln!(
                w,
                "<table>{}</table>",
                s.facts
                    .iter()
                    .map(|(k, v)| format!(
                        "<tr><td class=\"meta\" style=\"width:240px\">{}</td><td>{}</td></tr>",
                        esc(k),
                        esc(v)
                    ))
                    .collect::<String>()
            )?;
        }
        for f in sorted(&s.findings) {
            let cls = match f.severity {
                Severity::High => "high",
                Severity::Medium => "medium",
                Severity::Low => "low",
                Severity::Info => "info",
            };
            writeln!(
                w,
                "<div class=\"f {cls}\"><h4>{}</h4><span class=\"tag\">{} {}</span><span class=\"tag\">{} {}</span>{}<div>{}</div>",
                esc(&f.title),
                tr("gravedad", "severity"),
                f.severity.label(),
                tr("confianza", "confidence"),
                f.confidence.label(),
                f.address.map(|a| format!("<span class=\"tag mono\">{a:#x}</span>")).unwrap_or_default(),
                esc(&f.detail)
            )?;
            if !f.evidence.is_empty() {
                writeln!(
                    w,
                    "<ul class=\"ev\">{}</ul>",
                    f.evidence
                        .iter()
                        .map(|e| format!(
                            "<li>{}{}</li>",
                            e.address
                                .map(|a| format!("<code>{a:#x}</code> "))
                                .unwrap_or_default(),
                            esc(&e.text)
                        ))
                        .collect::<String>()
                )?;
            }
            if let Some(u) = &f.undo {
                writeln!(
                    w,
                    "<div class=\"undo\"><b>{}:</b> {}</div>",
                    tr("Cómo deshacerlo / rodearlo", "How to undo / bypass it"),
                    esc(u)
                )?;
            }
            writeln!(w, "</div>")?;
        }
        for t in &s.tables {
            html_table(t, w)?;
        }
    }
    writeln!(w, "</main></body></html>")
}
