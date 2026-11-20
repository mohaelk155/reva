//! Renderizadores: txt (estilo IDA), Markdown (+mermaid), JSON y HTML navegable.

use crate::model::DocIndex;
use crate::model::*;
use reva_analysis::listing::{format_lines, Line};
use reva_core::Va;
use std::collections::HashSet;
use std::io::{self, Write};

/// Formato de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Txt,
    Markdown,
    Json,
    Html,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        Some(match s.to_ascii_lowercase().as_str() {
            "txt" | "text" | "ida" | "asm" => Format::Txt,
            "md" | "markdown" => Format::Markdown,
            "json" => Format::Json,
            "html" | "htm" => Format::Html,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Txt => "txt",
            Format::Markdown => "md",
            Format::Json => "json",
            Format::Html => "html",
        }
    }
}

/// Escribe `doc` en el formato pedido.
/// Frases de la exportación en inglés (`--lang en`).
const EXPORT_EN: &[(&str, &str)] = &[
    ("exportación de análisis", "analysis export"),
    (
        "AVISO: exportación truncada por el límite de funciones",
        "WARNING: export truncated by the function limit",
    ),
    (
        "Exportación truncada por el límite de funciones",
        "Export truncated by the function limit",
    ),
    ("Strings referenciadas", "Referenced strings"),
    ("Clases referenciadas", "Referenced classes"),
    ("implementador único", "unique implementor"),
    ("dependencia nivel", "dependency level"),
    ("dependencias", "dependencies"),
    ("en el binario", "in the binary"),
    ("cobertura", "coverage"),
    ("nivel(es)", "level(s)"),
    ("Selección", "Selection"),
    ("Funciones", "Functions"),
    ("Función", "Function"),
    ("Dirección", "Address"),
    ("dirección", "address"),
    ("Tamaño", "Size"),
    ("tamaño", "size"),
    ("Categoría", "Category"),
    ("Valor", "Value"),
    ("Usada en", "Used in"),
    ("Llegó desde", "Reached from"),
    ("Nivel", "Level"),
    ("Clases", "Classes"),
    ("raíz", "root"),
    ("(de ", "(of "),
    ("lang=\"es\"", "lang=\"en\""),
];

pub fn render(doc: &ExportDoc, format: Format, w: &mut dyn Write) -> io::Result<()> {
    if reva_core::i18n::is_en() && !matches!(format, Format::Json) {
        let mut buf: Vec<u8> = Vec::new();
        render_es(doc, format, &mut buf)?;
        let text = String::from_utf8_lossy(&buf);
        return w.write_all(reva_core::i18n::replace_phrases(&text, EXPORT_EN).as_bytes());
    }
    render_es(doc, format, w)
}

fn render_es(doc: &ExportDoc, format: Format, w: &mut dyn Write) -> io::Result<()> {
    match format {
        Format::Txt => txt(doc, w),
        Format::Markdown => markdown(doc, w),
        Format::Json => {
            serde_json::to_writer_pretty(&mut *w, doc).map_err(io::Error::other)?;
            writeln!(w)
        }
        Format::Html => html(doc, w),
    }
}

fn level(d: u32) -> String {
    if d == 0 {
        "raíz".into()
    } else {
        d.to_string()
    }
}

fn short(s: &str, n: usize) -> String {
    let clean: String = s.chars().map(|c| if c == '\n' { '⏎' } else { c }).collect();
    if clean.chars().count() > n {
        format!("{}…", clean.chars().take(n).collect::<String>())
    } else {
        clean
    }
}

fn site_desc(ix: &DocIndex, site: Va) -> String {
    match ix.containing(site) {
        Some(f) if site == f.address => f.name.clone(),
        Some(f) => format!("{}+{:#x}", f.name, site - f.address),
        None => format!("{site:#x}"),
    }
}

fn counts(doc: &ExportDoc) -> (usize, usize) {
    let roots = doc.functions.iter().filter(|f| f.depth == 0).count();
    (roots, doc.functions.len() - roots)
}

// =====================================================================
// TXT
// =====================================================================

const RULE: &str = "; ============================================================================";
const THIN: &str = "; ----------------------------------------------------------------------------";

fn txt(doc: &ExportDoc, w: &mut dyn Write) -> io::Result<()> {
    let ix = doc.index();
    let b = &doc.binary;
    let (roots, deps) = counts(doc);
    writeln!(w, "{RULE}")?;
    writeln!(w, "; {} — exportación de análisis", doc.tool)?;
    writeln!(
        w,
        "; Binario:   {} · {} · {}{}",
        b.file,
        b.arch,
        b.filetype,
        b.platform
            .as_ref()
            .map(|p| format!(" · {p}"))
            .unwrap_or_default()
    )?;
    if let Some(u) = &b.uuid {
        writeln!(w, "; UUID:      {u}")?;
    }
    writeln!(
        w,
        "; Selección: {} · dependencias: {} nivel(es)",
        doc.selection.describe(),
        doc.depth
    )?;
    writeln!(
        w,
        "; Funciones: {roots} raíz + {deps} dependencias (de {} en el binario, cobertura {:.1}%)",
        b.functions_total, b.coverage_percent
    )?;
    if doc.truncated {
        writeln!(
            w,
            "; AVISO: exportación truncada por el límite de funciones"
        )?;
    }
    writeln!(w, "{RULE}\n;\n; ÍNDICE")?;
    writeln!(
        w,
        ";  {:>4}  {:<5} {:>14}  {:>7}  nombre",
        "#", "nivel", "dirección", "tamaño"
    )?;
    for (i, f) in doc.functions.iter().enumerate() {
        let via = f
            .via
            .map(|v| format!("   ← {}", ix.name_of(v)))
            .unwrap_or_default();
        writeln!(
            w,
            ";  {:>4}  {:<5} {:>#14x}  {:>7}  {}{via}",
            i + 1,
            level(f.depth),
            f.address,
            f.size,
            f.name
        )?;
    }
    if !doc.strings.is_empty() {
        writeln!(w, ";\n; STRINGS REFERENCIADAS ({})", doc.strings.len())?;
        for s in &doc.strings {
            let users: Vec<String> = s.sites.iter().map(|&x| site_desc(&ix, x)).collect();
            writeln!(
                w,
                ";   {:#x}  {:<12} \"{}\"   ← {}",
                s.address,
                s.category,
                short(&s.value, 100),
                users.join(", ")
            )?;
        }
    }
    if !doc.imports.is_empty() {
        writeln!(w, ";\n; IMPORTS USADOS ({})", doc.imports.len())?;
        for i in &doc.imports {
            let users: Vec<String> = i.users.iter().map(|&u| ix.name_of(u)).collect();
            writeln!(w, ";   {:<32} ← {}", i.name, users.join(", "))?;
        }
    }
    if !doc.selectors.is_empty() {
        writeln!(
            w,
            ";\n; SELECTORES ({}): {}",
            doc.selectors.len(),
            doc.selectors.join(", ")
        )?;
    }
    if !doc.classes.is_empty() {
        writeln!(
            w,
            "; CLASES REFERENCIADAS ({}): {}",
            doc.classes.len(),
            doc.classes.join(", ")
        )?;
    }
    writeln!(w, ";")?;

    for (i, f) in doc.functions.iter().enumerate() {
        writeln!(w, "\n{RULE}")?;
        writeln!(
            w,
            "; [{}] {}   ({})",
            i + 1,
            f.name,
            if f.depth == 0 {
                "raíz".into()
            } else {
                format!("dependencia nivel {}", f.depth)
            }
        )?;
        if let Some(m) = &f.objc_method {
            writeln!(w, "; {m}")?;
        }
        let flags = if f.flags.is_empty() {
            String::new()
        } else {
            format!(" · {}", f.flags.join(", "))
        };
        writeln!(
            w,
            "; {:#x}-{:#x} · {} bytes · {} instrucciones · {} bloques · origen {}{flags}",
            f.address, f.end, f.size, f.insn_count, f.blocks, f.source
        )?;
        if !f.callers.is_empty() {
            writeln!(w, "; Llamada desde ({}):", f.callers.len())?;
            for c in &f.callers {
                writeln!(w, ";   {:<9} {:#x}  {}", c.kind, c.site, c.name)?;
            }
        }
        if !f.callees.is_empty() {
            let n: Vec<&str> = f.callees.iter().map(|c| c.name.as_str()).collect();
            writeln!(w, "; Llama a: {}", n.join(", "))?;
        }
        for m in &f.msgsends {
            let imp = m.imp.map(|i| format!(" → {i:#x}")).unwrap_or_default();
            writeln!(
                w,
                "; msgSend  {:#x}  {}{imp}{}",
                m.site,
                m.label,
                if m.unique {
                    " (implementador único)"
                } else {
                    ""
                }
            )?;
        }
        for s in &f.strings {
            writeln!(
                w,
                "; string   {:#x}  {:<10} \"{}\"",
                s.address,
                s.category,
                short(&s.value, 100)
            )?;
        }
        for d in &f.data {
            writeln!(
                w,
                "; dato     {:#x}  {:<28} {:<6} {}",
                d.address, d.name, d.access, d.value
            )?;
        }
        for (pc, iv) in &f.ivars {
            writeln!(w, "; ivar     {pc:#x}  {iv}")?;
        }
        writeln!(w, "{THIN}")?;
        for l in format_lines(&f.lines) {
            writeln!(w, "{l}")?;
        }
    }
    Ok(())
}

// =====================================================================
// MARKDOWN
// =====================================================================

fn md_cell(s: &str) -> String {
    short(s, 120).replace('|', "\\|").replace('`', "'")
}

fn anchor(va: Va) -> String {
    format!("f-{va:x}")
}

fn md_link(ix: &DocIndex, va: Va, name: &str) -> String {
    if ix.function(va).is_some() {
        format!("[`{}`](#{})", name.replace('`', "'"), anchor(va))
    } else {
        format!("`{}`", name.replace('`', "'"))
    }
}

fn markdown(doc: &ExportDoc, w: &mut dyn Write) -> io::Result<()> {
    let ix = doc.index();
    let b = &doc.binary;
    let (roots, deps) = counts(doc);
    writeln!(w, "# Reva · {} — {}\n", b.file, doc.selection.describe())?;
    writeln!(w, "| | |\n|---|---|")?;
    writeln!(
        w,
        "| Binario | `{}` · {} · {} |",
        b.file, b.arch, b.filetype
    )?;
    if let Some(p) = &b.platform {
        writeln!(w, "| Plataforma | {p} |")?;
    }
    if let Some(u) = &b.uuid {
        writeln!(w, "| UUID | `{u}` |")?;
    }
    writeln!(w, "| Selección | {} |", md_cell(&doc.selection.describe()))?;
    writeln!(w, "| Dependencias | {} nivel(es) |", doc.depth)?;
    writeln!(
        w,
        "| Funciones | {roots} raíz + {deps} dependencias (de {} · cobertura {:.1}%) |",
        b.functions_total, b.coverage_percent
    )?;
    writeln!(w, "| Generado por | {} |\n", doc.tool)?;
    if doc.truncated {
        writeln!(w, "> ⚠ Exportación truncada por el límite de funciones.\n")?;
    }

    writeln!(w, "## Índice\n")?;
    writeln!(
        w,
        "| # | Nivel | Dirección | Tamaño | Función | Llegó desde |\n|---:|---|---|---:|---|---|"
    )?;
    for (i, f) in doc.functions.iter().enumerate() {
        let via = f
            .via
            .map(|v| md_link(&ix, v, &ix.name_of(v)))
            .unwrap_or_default();
        writeln!(
            w,
            "| {} | {} | `{:#x}` | {} | {} | {via} |",
            i + 1,
            level(f.depth),
            f.address,
            f.size,
            md_link(&ix, f.address, &f.name)
        )?;
    }

    if !doc.edges.is_empty() && doc.functions.len() <= 120 {
        writeln!(w, "\n## Grafo de llamadas\n\n```mermaid\ngraph LR")?;
        for f in &doc.functions {
            let style = if f.depth == 0 { ":::root" } else { "" };
            writeln!(
                w,
                "  n{:x}[\"{}\"]{style}",
                f.address,
                f.name.replace('"', "#quot;")
            )?;
        }
        for (a, c) in &doc.edges {
            writeln!(w, "  n{a:x} --> n{c:x}")?;
        }
        writeln!(w, "  classDef root fill:#2d6cdf,color:#fff\n```")?;
    }

    if !doc.strings.is_empty() {
        writeln!(w, "\n## Strings referenciadas ({})\n", doc.strings.len())?;
        writeln!(
            w,
            "| Dirección | Categoría | Valor | Usada en |\n|---|---|---|---|"
        )?;
        for s in &doc.strings {
            let users: Vec<String> = s
                .sites
                .iter()
                .map(|&x| md_cell(&site_desc(&ix, x)))
                .collect();
            writeln!(
                w,
                "| `{:#x}` | {} | `{}` | {} |",
                s.address,
                s.category,
                md_cell(&s.value),
                users.join("<br>")
            )?;
        }
    }
    if !doc.imports.is_empty() {
        writeln!(w, "\n## Imports usados ({})\n", doc.imports.len())?;
        writeln!(w, "| Import | Usado por |\n|---|---|")?;
        for i in &doc.imports {
            let users: Vec<String> = i
                .users
                .iter()
                .map(|&u| md_link(&ix, u, &ix.name_of(u)))
                .collect();
            writeln!(w, "| `{}` | {} |", i.name, users.join(", "))?;
        }
    }
    if !doc.selectors.is_empty() || !doc.classes.is_empty() {
        writeln!(w, "\n## Objective-C\n")?;
        if !doc.classes.is_empty() {
            writeln!(
                w,
                "**Clases referenciadas:** {}\n",
                doc.classes
                    .iter()
                    .map(|c| format!("`{c}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )?;
        }
        if !doc.selectors.is_empty() {
            writeln!(
                w,
                "**Selectores:** {}\n",
                doc.selectors
                    .iter()
                    .map(|c| format!("`{c}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )?;
        }
    }

    writeln!(w, "\n## Funciones")?;
    for (i, f) in doc.functions.iter().enumerate() {
        writeln!(
            w,
            "\n<a id=\"{}\"></a>\n### {}. `{}`\n",
            anchor(f.address),
            i + 1,
            f.name.replace('`', "'")
        )?;
        if let Some(m) = &f.objc_method {
            writeln!(w, "_{m}_\n")?;
        }
        let flags = if f.flags.is_empty() {
            String::new()
        } else {
            format!(" · **{}**", f.flags.join(", "))
        };
        writeln!(
            w,
            "- `{:#x}`–`{:#x}` · {} bytes · {} instrucciones · {} bloques · origen `{}` · {}{flags}",
            f.address,
            f.end,
            f.size,
            f.insn_count,
            f.blocks,
            f.source,
            if f.depth == 0 { "raíz".to_string() } else { format!("dependencia nivel {}", f.depth) }
        )?;
        if !f.callers.is_empty() {
            let c: Vec<String> = f
                .callers
                .iter()
                .map(|c| {
                    format!(
                        "{} ({} `{:#x}`)",
                        md_link(&ix, c.address, &c.name),
                        c.kind,
                        c.site
                    )
                })
                .collect();
            writeln!(w, "- **Llamada desde:** {}", c.join(", "))?;
        }
        if !f.callees.is_empty() {
            let c: Vec<String> = f
                .callees
                .iter()
                .map(|c| md_link(&ix, c.address, &c.name))
                .collect();
            writeln!(w, "- **Llama a:** {}", c.join(", "))?;
        }
        if !f.msgsends.is_empty() {
            writeln!(w, "- **objc_msgSend:**")?;
            for m in &f.msgsends {
                let target = match m.imp {
                    Some(i) => format!(" → {}", md_link(&ix, i, &format!("{i:#x}"))),
                    None => String::new(),
                };
                writeln!(
                    w,
                    "  - `{:#x}` `{}`{target}{}",
                    m.site,
                    m.label.replace('`', "'"),
                    if m.unique {
                        " _(implementador único)_"
                    } else {
                        ""
                    }
                )?;
            }
        }
        if !f.strings.is_empty() {
            writeln!(w, "- **Strings:**")?;
            for s in &f.strings {
                writeln!(
                    w,
                    "  - `{:#x}` _{}_ `{}`",
                    s.address,
                    s.category,
                    md_cell(&s.value)
                )?;
            }
        }
        if !f.data.is_empty() {
            writeln!(w, "- **Datos:**")?;
            for d in &f.data {
                writeln!(
                    w,
                    "  - `{:#x}` `{}` ({}) — {}",
                    d.address,
                    md_cell(&d.name),
                    d.access,
                    md_cell(&d.value)
                )?;
            }
        }
        if !f.ivars.is_empty() {
            let iv: Vec<String> = f
                .ivars
                .iter()
                .map(|(pc, s)| format!("`{pc:#x}` {}", md_cell(s)))
                .collect();
            writeln!(w, "- **ivars:** {}", iv.join(" · "))?;
        }
        if !f.lines.is_empty() {
            writeln!(w, "\n```asm")?;
            for l in format_lines(&f.lines) {
                writeln!(w, "{l}")?;
            }
            writeln!(w, "```")?;
        }
    }
    Ok(())
}

// =====================================================================
// HTML
// =====================================================================

pub fn esc(s: &str) -> String {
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

fn h_link(ix: &DocIndex, lines: &HashSet<Va>, va: Va, text: &str) -> String {
    if ix.function(va).is_some() {
        format!("<a href=\"#{}\">{}</a>", anchor(va), esc(text))
    } else if lines.contains(&va) {
        format!("<a href=\"#l-{va:x}\">{}</a>", esc(text))
    } else {
        esc(text)
    }
}

const CSS: &str = r#"
:root{--bg:#0f1115;--panel:#161a22;--fg:#d6dbe4;--mut:#7d8697;--acc:#5aa2ff;--ok:#7fd18b;--str:#e8c07d;--mn:#c792ea;--bd:#252b37}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:14px/1.45 -apple-system,Segoe UI,Roboto,sans-serif}
a{color:var(--acc);text-decoration:none}a:hover{text-decoration:underline}
#side{position:fixed;top:0;left:0;bottom:0;width:330px;overflow:auto;background:var(--panel);border-right:1px solid var(--bd);padding:12px}
#side input{width:100%;padding:7px 9px;border-radius:6px;border:1px solid var(--bd);background:#0c0e12;color:var(--fg)}
#side ol{padding-left:0;list-style:none;margin:10px 0}#side li{padding:2px 0;font:12px/1.4 ui-monospace,Menlo,monospace;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.lvl{display:inline-block;min-width:34px;color:var(--mut)}
main{margin-left:330px;padding:20px 28px;max-width:1500px}
h1{font-size:20px;margin:0 0 8px}h2{font-size:17px;border-bottom:1px solid var(--bd);padding-bottom:6px;margin-top:34px}
table{border-collapse:collapse;margin:8px 0;font-size:13px}td,th{border:1px solid var(--bd);padding:4px 8px;text-align:left;vertical-align:top}th{background:var(--panel)}
.meta{color:var(--mut);font-size:13px}.tag{display:inline-block;background:#232a38;border-radius:4px;padding:0 6px;margin-right:4px;font-size:12px}
section.fn{border:1px solid var(--bd);border-radius:8px;padding:10px 14px;margin:18px 0;background:#12151b}
section.fn h3{margin:4px 0;font:600 15px ui-monospace,Menlo,monospace}
pre{background:#0b0d11;border:1px solid var(--bd);border-radius:6px;padding:10px;overflow:auto;font:12.5px/1.5 ui-monospace,Menlo,monospace}
.ad{color:var(--mut)}.wd{color:#4d5566}.mn{color:var(--mn)}.cm{color:var(--ok)}.lb{color:var(--acc);font-weight:600}
.s{color:var(--str)}ul.refs{margin:4px 0 4px 18px;padding:0;font-size:13px}
.hl{background:#2b3a55}
"#;

const JS: &str = r#"
const q=document.getElementById('q');
q.addEventListener('input',()=>{const t=q.value.toLowerCase();
document.querySelectorAll('#idx li').forEach(li=>{li.style.display=li.textContent.toLowerCase().includes(t)?'':'none'});});
window.addEventListener('hashchange',()=>{document.querySelectorAll('.hl').forEach(e=>e.classList.remove('hl'));
const e=document.getElementById(location.hash.slice(1));if(e&&e.tagName==='SPAN')e.classList.add('hl');});
"#;

/// Escapa un comentario y enlaza las direcciones `→ 0x…` a funciones/instrucciones exportadas.
fn link_comment(ix: &DocIndex, lines: &HashSet<Va>, c: &str) -> String {
    let Some(pos) = c.find("→ 0x") else {
        return esc(c);
    };
    let (head, rest) = c.split_at(pos);
    let hex_start = "→ 0x".len();
    let hex: String = rest
        .get(hex_start..)
        .unwrap_or("")
        .chars()
        .take_while(|ch| ch.is_ascii_hexdigit())
        .collect();
    let Ok(va) = u64::from_str_radix(&hex, 16) else {
        return esc(c);
    };
    let tail = rest.get(hex_start + hex.len()..).unwrap_or("");
    format!(
        "{}→ {}{}",
        esc(head),
        h_link(ix, lines, va, &format!("{va:#x}")),
        esc(tail)
    )
}

fn html_line(ix: &DocIndex, lines: &HashSet<Va>, l: &Line) -> String {
    let mut out = String::new();
    if let Some(lb) = &l.label {
        if !lb.is_empty() {
            out.push_str(&format!("<span class=\"lb\">{}:</span>\n", esc(lb)));
        }
    }
    let mut ops = esc(&l.operands);
    if let Some(t) = l.target {
        // El operando ya trae el nombre del destino: convertirlo en enlace.
        let shown = l
            .operands
            .rsplit(", ")
            .next()
            .unwrap_or(&l.operands)
            .to_string();
        let linked = h_link(ix, lines, t, &shown);
        if linked != esc(&shown) {
            ops = esc(&l.operands).replacen(&esc(&shown), &linked, 1);
        }
    }
    let cm = l
        .comment
        .as_ref()
        .map(|c| {
            format!(
                "  <span class=\"cm\">; {}</span>",
                link_comment(ix, lines, c)
            )
        })
        .unwrap_or_default();
    let text = format!(
        "{:<8}{}",
        l.mnemonic,
        if l.operands.is_empty() {
            String::new()
        } else {
            format!(" {}", l.operands)
        }
    );
    let pad = 44usize.saturating_sub(text.chars().count());
    out.push_str(&format!(
        "<span id=\"l-{:x}\"><span class=\"ad\">  {:>12x}</span>  <span class=\"wd\">{:<8}</span>  <span class=\"mn\">{:<8}</span>{}{}{}</span>\n",
        l.addr,
        l.addr,
        l.hex(),
        esc(&l.mnemonic),
        if l.operands.is_empty() { String::new() } else { format!(" {ops}") },
        " ".repeat(if l.comment.is_some() { pad } else { 0 }),
        cm
    ));
    out
}

fn html(doc: &ExportDoc, w: &mut dyn Write) -> io::Result<()> {
    let ix = doc.index();
    let b = &doc.binary;
    let (roots, deps) = counts(doc);
    let line_set: HashSet<Va> = doc
        .functions
        .iter()
        .flat_map(|f| f.lines.iter().map(|l| l.addr))
        .collect();
    writeln!(w, "<!DOCTYPE html>\n<html lang=\"es\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">")?;
    writeln!(
        w,
        "<title>Reva · {} — {}</title><style>{CSS}</style></head><body>",
        esc(&b.file),
        esc(&doc.selection.describe())
    )?;
    // Índice lateral
    writeln!(w, "<nav id=\"side\"><input id=\"q\" placeholder=\"Filtrar funciones…\" autocomplete=\"off\"><ol id=\"idx\">")?;
    for f in &doc.functions {
        writeln!(
            w,
            "<li><span class=\"lvl\">{}</span><a href=\"#{}\">{}</a></li>",
            level(f.depth),
            anchor(f.address),
            esc(&f.name)
        )?;
    }
    writeln!(w, "</ol></nav><main>")?;
    writeln!(w, "<h1>Reva · {}</h1>", esc(&b.file))?;
    writeln!(
        w,
        "<p class=\"meta\">{} · {}{}{} · Selección: <b>{}</b> · dependencias: {} nivel(es) · {roots} raíz + {deps} dependencias (de {}) · {}</p>",
        esc(&b.arch),
        esc(&b.filetype),
        b.platform.as_ref().map(|p| format!(" · {}", esc(p))).unwrap_or_default(),
        b.uuid.as_ref().map(|u| format!(" · UUID {}", esc(u))).unwrap_or_default(),
        esc(&doc.selection.describe()),
        doc.depth,
        b.functions_total,
        esc(&doc.tool)
    )?;
    if doc.truncated {
        writeln!(
            w,
            "<p class=\"s\">⚠ Exportación truncada por el límite de funciones.</p>"
        )?;
    }

    if !doc.strings.is_empty() {
        writeln!(w, "<h2 id=\"strings\">Strings referenciadas ({})</h2><table><tr><th>Dirección</th><th>Categoría</th><th>Valor</th><th>Usada en</th></tr>", doc.strings.len())?;
        for s in &doc.strings {
            let users: Vec<String> = s
                .sites
                .iter()
                .map(|&x| h_link(&ix, &line_set, x, &site_desc(&ix, x)))
                .collect();
            writeln!(
                w,
                "<tr><td>{:#x}</td><td>{}</td><td class=\"s\">{}</td><td>{}</td></tr>",
                s.address,
                esc(&s.category),
                esc(&short(&s.value, 200)),
                users.join("<br>")
            )?;
        }
        writeln!(w, "</table>")?;
    }
    if !doc.imports.is_empty() {
        writeln!(w, "<h2 id=\"imports\">Imports usados ({})</h2><table><tr><th>Import</th><th>Usado por</th></tr>", doc.imports.len())?;
        for i in &doc.imports {
            let users: Vec<String> = i
                .users
                .iter()
                .map(|&u| h_link(&ix, &line_set, u, &ix.name_of(u)))
                .collect();
            writeln!(
                w,
                "<tr><td>{}</td><td>{}</td></tr>",
                esc(&i.name),
                users.join(", ")
            )?;
        }
        writeln!(w, "</table>")?;
    }
    if !doc.selectors.is_empty() || !doc.classes.is_empty() {
        writeln!(w, "<h2 id=\"objc\">Objective-C</h2>")?;
        if !doc.classes.is_empty() {
            writeln!(
                w,
                "<p><b>Clases:</b> {}</p>",
                doc.classes
                    .iter()
                    .map(|c| format!("<span class=\"tag\">{}</span>", esc(c)))
                    .collect::<Vec<_>>()
                    .join("")
            )?;
        }
        if !doc.selectors.is_empty() {
            writeln!(
                w,
                "<p><b>Selectores:</b> {}</p>",
                doc.selectors
                    .iter()
                    .map(|c| format!("<span class=\"tag\">{}</span>", esc(c)))
                    .collect::<Vec<_>>()
                    .join("")
            )?;
        }
    }

    writeln!(
        w,
        "<h2 id=\"funcs\">Funciones ({})</h2>",
        doc.functions.len()
    )?;
    for f in &doc.functions {
        writeln!(
            w,
            "<section class=\"fn\" id=\"{}\"><h3>{}</h3>",
            anchor(f.address),
            esc(&f.name)
        )?;
        let mut tags = vec![if f.depth == 0 {
            "raíz".to_string()
        } else {
            format!("nivel {}", f.depth)
        }];
        tags.extend(f.flags.iter().cloned());
        writeln!(
            w,
            "<p class=\"meta\">{:#x}–{:#x} · {} bytes · {} instrucciones · {} bloques · origen {} {}{}</p>",
            f.address,
            f.end,
            f.size,
            f.insn_count,
            f.blocks,
            esc(&f.source),
            tags.iter().map(|t| format!("<span class=\"tag\">{}</span>", esc(t))).collect::<String>(),
            f.objc_method.as_ref().map(|m| format!(" · {}", esc(m))).unwrap_or_default()
        )?;
        if let Some(v) = f.via {
            writeln!(
                w,
                "<p class=\"meta\">Incluida por: {}</p>",
                h_link(&ix, &line_set, v, &ix.name_of(v))
            )?;
        }
        if !f.callers.is_empty() {
            writeln!(w, "<b>Llamada desde</b><ul class=\"refs\">")?;
            for c in &f.callers {
                writeln!(
                    w,
                    "<li>{} <span class=\"meta\">{} en {}</span></li>",
                    h_link(&ix, &line_set, c.address, &c.name),
                    esc(&c.kind),
                    h_link(&ix, &line_set, c.site, &format!("{:#x}", c.site))
                )?;
            }
            writeln!(w, "</ul>")?;
        }
        if !f.callees.is_empty() {
            let c: Vec<String> = f
                .callees
                .iter()
                .map(|c| h_link(&ix, &line_set, c.address, &c.name))
                .collect();
            writeln!(w, "<p><b>Llama a:</b> {}</p>", c.join(", "))?;
        }
        if !f.strings.is_empty() {
            writeln!(w, "<b>Strings</b><ul class=\"refs\">")?;
            for s in &f.strings {
                writeln!(
                    w,
                    "<li><span class=\"meta\">{:#x} {}</span> <span class=\"s\">\"{}\"</span></li>",
                    s.address,
                    esc(&s.category),
                    esc(&short(&s.value, 200))
                )?;
            }
            writeln!(w, "</ul>")?;
        }
        if !f.data.is_empty() {
            writeln!(w, "<b>Datos</b><ul class=\"refs\">")?;
            for d in &f.data {
                writeln!(w, "<li><span class=\"meta\">{:#x}</span> {} <span class=\"meta\">({})</span> — {}</li>", d.address, esc(&d.name), esc(&d.access), esc(&d.value))?;
            }
            writeln!(w, "</ul>")?;
        }
        if !f.lines.is_empty() {
            write!(w, "<pre>")?;
            for l in &f.lines {
                if l.label.as_deref() == Some("") {
                    writeln!(
                        w,
                        "<span class=\"wd\">                  ; ··· hueco ···</span>"
                    )?;
                    continue;
                }
                write!(w, "{}", html_line(&ix, &line_set, l))?;
            }
            writeln!(w, "</pre>")?;
        }
        writeln!(w, "</section>")?;
    }
    writeln!(w, "</main><script>{JS}</script></body></html>")?;
    Ok(())
}
