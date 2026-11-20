//! Subcomandos que usan el análisis de código.

use crate::{print_json, R};
use reva_analysis::listing::{describe_data, function_lines, linear_lines, Line};
use reva_analysis::{Analysis, StringCategory, StringKind, XrefKind};
use reva_macho::MachO;
use serde::Serialize;

fn resolve(a: &Analysis, what: &str) -> R<u64> {
    a.resolve(what)
        .ok_or_else(|| format!("no encuentro '{what}' (usa 0x…, un nombre o -[Clase sel])"))
}

fn kind_name(k: XrefKind) -> &'static str {
    match k {
        XrefKind::Call => "call",
        XrefKind::TailCall => "tailcall",
        XrefKind::Jump => "jump",
        XrefKind::CondJump => "cjump",
        XrefKind::JumpTable => "switch",
        XrefKind::ObjcMsgSend => "msgSend",
        XrefKind::Read => "read",
        XrefKind::Write => "write",
        XrefKind::AddrOf => "addr",
        XrefKind::DataPtr => "ptr",
    }
}

pub fn functions(_img: &MachO, a: &Analysis, filter: Option<&str>, json: bool) -> R<()> {
    let fs: Vec<_> = a
        .functions
        .iter()
        .filter(|f| filter.is_none_or(|q| f.name.contains(q)))
        .collect();
    if json {
        return print_json(&fs);
    }
    outln!(
        "{:>14}  {:>7} {:>5} {:>4}  {:<15} {:>7}  {}",
        reva_core::i18n::tr("inicio", "start"),
        reva_core::i18n::tr("tamaño", "size"),
        "insn",
        reva_core::i18n::tr("blq", "blk"),
        reva_core::i18n::tr("origen", "source"),
        reva_core::i18n::tr("llamant", "callers"),
        reva_core::i18n::tr("nombre", "name")
    );
    for f in &fs {
        let callers = a
            .xrefs_to(f.start)
            .iter()
            .filter(|x| {
                x.kind.is_code() && x.kind != XrefKind::CondJump && x.kind != XrefKind::Jump
            })
            .count();
        let mut tags = Vec::new();
        if f.noreturn {
            tags.push("noreturn".to_string());
        }
        if let Some(t) = f.thunk_to {
            tags.push(format!("thunk→{}", a.describe(t)));
        }
        if !f.jump_tables.is_empty() {
            tags.push(format!("switch×{}", f.jump_tables.len()));
        }
        if f.is_leaf() {
            tags.push("leaf".into());
        }
        let tags = if tags.is_empty() {
            String::new()
        } else {
            format!("  [{}]", tags.join(", "))
        };
        outln!(
            "{:>#14x}  {:>7} {:>5} {:>4}  {:<15} {:>7}  {}{tags}",
            f.start,
            f.size(),
            f.insn_count,
            f.blocks.len(),
            format!("{:?}", f.source).to_lowercase(),
            callers,
            f.name
        );
    }
    let c = &a.coverage;
    outln!(
        "\n{} funciones · {} stubs · {} msgSend ({} resueltos a IMP) · cobertura {:.1}% de {:#x} bytes de código ({} huecos)",
        a.functions.len(),
        a.stubs.len(),
        a.msgsends.len(),
        a.msgsends.iter().filter(|m| m.imp.is_some()).count(),
        c.percent(),
        c.code_bytes,
        c.holes.len()
    );
    let t: Vec<String> = a
        .timings
        .iter()
        .map(|(n, s)| format!("{n} {:.0} ms", s * 1000.0))
        .collect();
    outln!("tiempos: {}", t.join(" · "));
    for (h, n) in c.holes.iter().take(10) {
        outln!("  hueco {h:#x} (+{n:#x})");
    }
    Ok(())
}

fn print_lines(lines: &[Line]) {
    for l in reva_analysis::listing::format_lines(lines) {
        outln!("{l}");
    }
}

pub fn disasm(img: &MachO, a: &Analysis, what: &str, count: Option<usize>, json: bool) -> R<()> {
    let va = resolve(a, what)?;
    if let Some(n) = count {
        let lines = linear_lines(img, a, va, n);
        return if json {
            print_json(&lines)
        } else {
            print_lines(&lines);
            Ok(())
        };
    }
    let f = a
        .function_containing(va)
        .ok_or_else(|| format!("{va:#x} no pertenece a ninguna función (usa --count N)"))?;
    let lines = function_lines(img, a, f);
    if json {
        #[derive(Serialize)]
        struct J<'a> {
            function: &'a reva_analysis::Function,
            callers: Vec<&'a reva_analysis::Xref>,
            lines: Vec<Line>,
        }
        return print_json(&J {
            function: f,
            callers: a.xrefs_to(f.start).iter().collect(),
            lines,
        });
    }
    outln!("; ==================================================================");
    outln!("; {}", f.name);
    if let Some(d) = a.demangled.get(&f.start) {
        outln!("; {d}");
    }
    if let Some(m) = &f.objc_method {
        if m != &f.name {
            outln!("; {m}");
        }
    }
    outln!(
        "; {:#x}-{:#x}  {} bytes · {} instrucciones · {} bloques · origen: {:?}{}{}",
        f.start,
        f.end,
        f.size(),
        f.insn_count,
        f.blocks.len(),
        f.source,
        if f.noreturn { " · NORETURN" } else { "" },
        f.thunk_to
            .map(|t| format!(" · thunk → {}", a.describe(t)))
            .unwrap_or_default()
    );
    let callers: Vec<_> = a
        .xrefs_to(f.start)
        .iter()
        .filter(|x| x.kind != XrefKind::CondJump && x.kind != XrefKind::Jump)
        .collect();
    if !callers.is_empty() {
        outln!("; referencias ({}):", callers.len());
        for x in callers.iter().take(20) {
            outln!(
                ";   {:<9} {:#x}  {}",
                kind_name(x.kind),
                x.from,
                a.describe(x.from)
            );
        }
    }
    if !f.callees.is_empty() {
        let names: Vec<String> = f
            .callees
            .iter()
            .map(|&c| {
                a.display_name(c)
                    .map_or_else(|| a.describe(c), str::to_string)
            })
            .collect();
        outln!("; llama a: {}", names.join(", "));
    }
    outln!("; ==================================================================");
    print_lines(&lines);
    Ok(())
}

/// Desensamblado de todas las funciones.
pub fn disasm_all(img: &MachO, a: &Analysis, json: bool) -> R<()> {
    if json {
        #[derive(Serialize)]
        struct F<'a> {
            name: &'a str,
            start: u64,
            lines: Vec<Line>,
        }
        let all: Vec<F> = a
            .functions
            .iter()
            .map(|f| F {
                name: &f.name,
                start: f.start,
                lines: function_lines(img, a, f),
            })
            .collect();
        return print_json(&all);
    }
    for f in &a.functions {
        outln!(
            "\n; ---------------- {} ({:#x}) ----------------",
            f.name,
            f.start
        );
        print_lines(&function_lines(img, a, f));
    }
    Ok(())
}

#[derive(Serialize)]
struct StrRow<'a> {
    #[serde(flatten)]
    s: &'a reva_analysis::StringItem,
    xrefs: Vec<String>,
}

pub fn strings(
    _img: &MachO,
    a: &Analysis,
    filter: Option<&str>,
    category: Option<&str>,
    all: bool,
    json: bool,
) -> R<()> {
    let cat = match category {
        Some(c) => {
            Some(StringCategory::parse(c).ok_or_else(|| format!("categoría desconocida: {c}"))?)
        }
        None => None,
    };
    let rows: Vec<StrRow> = a
        .strings
        .iter()
        .filter(|s| {
            all || cat.is_some()
                || !matches!(
                    s.kind,
                    StringKind::ObjcMethName | StringKind::ObjcClassName | StringKind::ObjcMethType
                )
        })
        .filter(|s| cat.is_none_or(|c| s.category == c))
        .filter(|s| !a.is_cfstring_backing(s))
        .filter(|s| filter.is_none_or(|q| s.value.to_lowercase().contains(&q.to_lowercase())))
        .map(|s| StrRow {
            s,
            xrefs: a
                .string_xrefs(s)
                .iter()
                .map(|x| a.describe(x.from))
                .collect(),
        })
        .collect();
    if json {
        return print_json(&rows);
    }
    for r in &rows {
        let xr = if r.xrefs.is_empty() {
            "  (sin xrefs)".to_string()
        } else {
            format!("  ← {}", r.xrefs.join(", "))
        };
        let kind = match r.s.kind {
            StringKind::CFString => "@",
            StringKind::Data => "d",
            StringKind::ObjcMethName => "s",
            _ => " ",
        };
        outln!(
            "{:>#12x} {kind} {:<12} \"{}\"{xr}",
            r.s.address,
            format!("{:?}", r.s.category).to_lowercase(),
            r.s.value.replace('\n', "\\n")
        );
    }
    outln!("\n{} strings", rows.len());
    Ok(())
}

pub fn xrefs(img: &MachO, a: &Analysis, what: &str, json: bool) -> R<()> {
    let va = resolve(a, what)?;
    let mut to: Vec<_> = a.xrefs_to(va).to_vec();
    if let Some(s) = a.string_at(va) {
        to = a.string_xrefs(s);
    }
    let from: Vec<_> = match a.function(va) {
        Some(f) => a.xrefs_from_range(f.start, f.end).to_vec(),
        None => a.xrefs_from(va).to_vec(),
    };
    if json {
        #[derive(Serialize)]
        struct J {
            address: u64,
            to: Vec<reva_analysis::Xref>,
            from: Vec<reva_analysis::Xref>,
        }
        return print_json(&J {
            address: va,
            to,
            from,
        });
    }
    outln!("{va:#x}  {}", a.describe(va));
    outln!("\nReferencias HACIA aquí ({}):", to.len());
    for x in &to {
        outln!(
            "  {:<9} {:>#12x}  {}",
            kind_name(x.kind),
            x.from,
            a.describe(x.from)
        );
    }
    let from: Vec<_> = from
        .into_iter()
        .filter(|x| x.kind != XrefKind::CondJump && x.kind != XrefKind::Jump)
        .collect();
    outln!("\nReferencias DESDE aquí ({}):", from.len());
    for x in &from {
        let d = if x.kind.is_code() {
            a.describe(x.to)
        } else {
            describe_data(img, a, x.to)
        };
        outln!(
            "  {:<9} {:>#12x} → {:#x}  {d}",
            kind_name(x.kind),
            x.from,
            x.to
        );
    }
    Ok(())
}

/// Selección de exportación a partir de las opciones del CLI.
pub fn selection(
    prefix: Option<String>,
    class: Option<String>,
    contains: Option<String>,
    range: Option<String>,
    functions: Vec<String>,
    all: bool,
) -> R<reva_export::Selection> {
    use reva_export::Selection;
    let mut picked = Vec::new();
    if let Some(p) = prefix {
        picked.push(Selection::Prefix(p));
    }
    if let Some(c) = class {
        picked.push(Selection::Class(c));
    }
    if let Some(c) = contains {
        picked.push(Selection::Contains(c));
    }
    if let Some(r) = range {
        let (a, b) = r.split_once('-').ok_or("rango: usa 0xINICIO-0xFIN")?;
        let p = |x: &str| {
            u64::from_str_radix(x.trim().trim_start_matches("0x"), 16)
                .map_err(|_| format!("dirección inválida: {x}"))
        };
        picked.push(Selection::Range {
            start: p(a)?,
            end: p(b)?,
        });
    }
    if !functions.is_empty() {
        picked.push(Selection::Names(functions));
    }
    if all {
        picked.push(Selection::All);
    }
    match picked.len() {
        1 => Ok(picked.remove(0)),
        0 => Err(
            "indica qué exportar: --prefix, --class, --contains, --range, --function o --all"
                .into(),
        ),
        _ => Err("usa solo un criterio de selección".into()),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn export(
    img: &MachO,
    objc: &reva_macho::objc::ObjcMetadata,
    a: &Analysis,
    file_name: &str,
    selection: reva_export::Selection,
    depth: u32,
    fmt: reva_export::Format,
    output: Option<std::path::PathBuf>,
    disassembly: bool,
) -> R<()> {
    let opts = reva_export::Options {
        selection,
        depth,
        disassembly,
        ..Default::default()
    };
    let doc = reva_export::build(img, objc, a, file_name, &opts);
    if doc.roots.is_empty() {
        return Err(format!(
            "ninguna función coincide con {}",
            opts.selection.describe()
        ));
    }
    let stem = std::path::Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "reva".into());
    let path = output
        .unwrap_or_else(|| format!("{stem}_{}.{}", opts.selection.slug(), fmt.extension()).into());
    if path.as_os_str() == "-" {
        let mut out = std::io::stdout().lock();
        return reva_export::render(&doc, fmt, &mut out).map_err(|e| e.to_string());
    }
    let f = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = std::io::BufWriter::new(f);
    reva_export::render(&doc, fmt, &mut w).map_err(|e| e.to_string())?;
    std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
    let roots = doc.functions.iter().filter(|f| f.depth == 0).count();
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    errln!(
        "exportado {} → {}  ({} raíz + {} dependencias, {} strings, {} imports, {:.1} KB)",
        opts.selection.describe(),
        path.display(),
        roots,
        doc.functions.len() - roots,
        doc.strings.len(),
        doc.imports.len(),
        size as f64 / 1024.0
    );
    Ok(())
}

/// ANALIZAR TODO desde el CLI: progreso por etapa + informe.
pub fn audit(
    img: &MachO,
    objc: &reva_macho::objc::ObjcMetadata,
    a: &Analysis,
    file_name: &str,
    format: Option<&str>,
    output: Option<std::path::PathBuf>,
) -> R<()> {
    use reva_audit::{Event, Severity};
    let on = |e: Event| {
        if let Event::Finished {
            number,
            elapsed_ms,
            findings,
            stage,
        } = e
        {
            let title = reva_audit::catalog().localize(stage.title());
            errln!("  [{number:>2}/14] {title:<32} {findings:>3} hallazgos  {elapsed_ms:>7.1} ms");
        }
    };
    errln!("ANALIZANDO: {file_name}");
    let report = reva_audit::run(img, objc, a, file_name, &on);
    match format {
        None => {
            outln!("\nDificultad de análisis: {:.1}/10", report.score.value);
            for s in &report.summary {
                outln!("  • {s}");
            }
            outln!("\nHallazgos ({}):", report.findings().count());
            let mut fs: Vec<_> = report.findings().collect();
            fs.sort_by_key(|f| (std::cmp::Reverse(f.severity), f.stage));
            for f in fs.iter().filter(|f| f.severity >= Severity::Low) {
                outln!(
                    "  {:<5} [{:>2}] {}{}",
                    f.severity.label().to_uppercase(),
                    f.stage.number(),
                    f.title,
                    f.address.map(|x| format!("  @ {x:#x}")).unwrap_or_default()
                );
            }
            let info = fs.iter().filter(|f| f.severity == Severity::Info).count();
            outln!("  (+{info} informativos · informe completo con --format html|md|json)");
            Ok(())
        }
        Some(fmt) => {
            let f = reva_audit::report::Format::parse(fmt)
                .ok_or_else(|| format!("formato desconocido: {fmt}"))?;
            let stem = std::path::Path::new(file_name)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "reva".into());
            let path = output.unwrap_or_else(|| format!("{stem}_informe.{}", f.extension()).into());
            if path.as_os_str() == "-" {
                let mut out = std::io::stdout().lock();
                return reva_audit::report::render(&report, f, &mut out).map_err(|e| e.to_string());
            }
            let file =
                std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut w = std::io::BufWriter::new(file);
            reva_audit::report::render(&report, f, &mut w).map_err(|e| e.to_string())?;
            std::io::Write::flush(&mut w).map_err(|e| e.to_string())?;
            errln!(
                "informe → {} ({} hallazgos, dificultad {:.1}/10)",
                path.display(),
                report.findings().count(),
                report.score.value
            );
            Ok(())
        }
    }
}
