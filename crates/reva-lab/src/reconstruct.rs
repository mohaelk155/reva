//! Verificación de reconstrucciones: el resultado de la ingeniería inversa no
//! es "parece plausible" sino algo que compila, se ejecuta y se contrasta.
//!
//! * `differential`: original y reconstrucción con los mismos casos
//!   (argumentos, stdin) → salida, código de salida y ficheros comparados.
//! * `oracle`: un generador (p. ej. un keygen reconstruido) produce valores
//!   que el binario original debe aceptar.
//! * `byte_compare`: compila la función reconstruida y compara su código con
//!   el de la función original (instrucciones normalizadas), como en los
//!   proyectos de decompilación "matching".

use crate::patch::{self, Arch};
use reva_live::process::{capture, compare_runs, RunSpec, Step};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Case {
    #[serde(default)]
    pub args: Vec<String>,
    pub stdin: Option<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    pub name: Option<String>,
}

fn run_case(cmd: &[String], c: &Case, timeout: Duration) -> Result<Value, String> {
    let (prog, base) = cmd.split_first().ok_or("comando vacío")?;
    let dir = std::env::temp_dir().join(format!("reva-case-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut s = RunSpec::new(prog);
    s.args = base.iter().cloned().chain(c.args.iter().cloned()).collect();
    s.pty = false;
    s.cwd = Some(dir.clone());
    s.env = c.env.clone();
    s.timeout = timeout;
    if let Some(i) = &c.stdin {
        s.steps = vec![Step { send: Some(i.clone()), close_stdin: true, ..Default::default() }];
    }
    let r = capture(&s);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn build(cmd: &[String], cwd: Option<&Path>) -> Result<Value, String> {
    let (p, a) = cmd.split_first().ok_or("comando de compilación vacío")?;
    let o = std::process::Command::new(p)
        .args(a)
        .current_dir(cwd.unwrap_or(Path::new(".")))
        .output()
        .map_err(|e| format!("no se pudo compilar ({p}): {e}"))?;
    let ok = o.status.success();
    let log = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if !ok {
        return Err(format!("la compilación falló:\n{}", log.lines().take(40).collect::<Vec<_>>().join("\n")));
    }
    Ok(json!({ "command": cmd, "ok": ok, "log": log.lines().take(40).collect::<Vec<_>>() }))
}

/// Ejecución diferencial original ↔ reconstrucción.
pub fn differential(original: &[String], candidate: &[String], build_cmd: Option<&[String]>, cases: &[Case], ignore: &[String], timeout: Duration) -> Result<Value, String> {
    let built = match build_cmd {
        Some(b) => Some(build(b, None)?),
        None => None,
    };
    let mut results = Vec::new();
    let mut pass = 0usize;
    for (k, c) in cases.iter().enumerate() {
        let a = run_case(original, c, timeout)?;
        let b = run_case(candidate, c, timeout)?;
        let cmp = compare_runs(&a, &b, ignore)?;
        let ok = cmp["output"]["equal"] == json!(true) && cmp["exit"]["equal"] == json!(true);
        pass += usize::from(ok);
        results.push(json!({
            "case": c.name.clone().unwrap_or_else(|| format!("#{k}")), "args": c.args, "stdin": c.stdin, "match": ok,
            "exit_original": a["exit"]["code"], "exit_candidate": b["exit"]["code"],
            "first_different_line": cmp["output"]["first_different_line"], "only_in_original": cmp["output"]["only_in_a"], "only_in_candidate": cmp["output"]["only_in_b"],
        }));
    }
    let total = cases.len();
    Ok(json!({
        "verdict": if total > 0 && pass == total { "all_cases_match" } else if pass == 0 { "no_case_matches" } else { "partial" },
        "passed": pass, "total": total, "pass_rate": if total == 0 { 0.0 } else { pass as f64 / total as f64 },
        "build": built, "cases": results,
        "note": "la coincidencia en los casos probados no demuestra equivalencia total: amplía los casos (bordes, errores, entradas largas)",
    }))
}

/// Oráculo: el generador produce un valor por entrada y el original debe aceptarlo.
/// `stdin_template` usa {input} y {generated}; `accept` es una regex sobre la salida
/// (o, si es None, código de salida 0).
pub fn oracle(original: &[String], generator: &[String], inputs: &[String], stdin_template: &str, accept: Option<&str>, timeout: Duration) -> Result<Value, String> {
    let re = accept.map(regex::Regex::new).transpose().map_err(|e| format!("invalid_request: {e}"))?;
    let mut ok = 0usize;
    let mut fails = Vec::new();
    for inp in inputs {
        let g = run_case(generator, &Case { args: vec![inp.clone()], ..Default::default() }, timeout)?;
        let generated = g["output"].as_str().unwrap_or("").trim().lines().last().unwrap_or("").trim().to_string();
        let stdin = stdin_template.replace("{input}", inp).replace("{generated}", &generated).replace("\\n", "\n");
        let r = run_case(original, &Case { stdin: Some(stdin), ..Default::default() }, timeout)?;
        let out = r["output"].as_str().unwrap_or("");
        let accepted = match &re {
            Some(re) => re.is_match(out),
            None => r["exit"]["code"] == json!(0),
        };
        if accepted {
            ok += 1;
        } else if fails.len() < 50 {
            fails.push(json!({ "input": inp, "generated": generated, "exit": r["exit"]["code"], "output_tail": out.lines().rev().take(3).collect::<Vec<_>>() }));
        }
    }
    Ok(json!({ "accepted": ok, "total": inputs.len(), "acceptance_rate": if inputs.is_empty() { 0.0 } else { ok as f64 / inputs.len() as f64 }, "failures": fails,
               "verdict": if !inputs.is_empty() && ok == inputs.len() { "generator_validated" } else { "generator_rejected" } }))
}

/// Bytes de una función en un objeto/binario (por símbolo).
pub fn function_bytes(b: &[u8], symbol: &str) -> Result<(Arch, u64, Vec<u8>), String> {
    use goblin::Object;
    let want = |n: &str| n == symbol || n.trim_start_matches('_') == symbol.trim_start_matches('_');
    match Object::parse(b).map_err(|e| e.to_string())? {
        Object::Elf(e) => {
            let arch = match e.header.e_machine {
                goblin::elf::header::EM_AARCH64 => Arch::Arm64,
                goblin::elf::header::EM_386 => Arch::X86,
                _ => Arch::X64,
            };
            for s in e.syms.iter().chain(e.dynsyms.iter()) {
                let name = e.strtab.get_at(s.st_name).or_else(|| e.dynstrtab.get_at(s.st_name)).unwrap_or("");
                if s.st_size > 0 && s.is_function() && want(name) {
                    let sh = e.section_headers.get(s.st_shndx).ok_or("sección inválida")?;
                    // en objetos (ET_REL) st_value es relativo a la sección
                    let off = if e.header.e_type == goblin::elf::header::ET_REL {
                        sh.sh_offset + s.st_value
                    } else {
                        sh.sh_offset + (s.st_value - sh.sh_addr)
                    };
                    let bytes = b.get(off as usize..(off + s.st_size) as usize).ok_or("función fuera del fichero")?.to_vec();
                    return Ok((arch, s.st_value, bytes));
                }
            }
            Err(format!("no existe la función {symbol} (¿binario sin símbolos? usa address+size)"))
        }
        Object::Mach(goblin::mach::Mach::Binary(m)) => {
            let arch = if m.header.cputype == 0x0100_000c { Arch::Arm64 } else { Arch::X64 };
            let mut syms: Vec<(String, u64, usize)> = m.symbols().filter_map(Result::ok).filter(|(_, n)| !n.is_stab() && n.n_sect > 0).map(|(s, n)| (s.to_string(), n.n_value, n.n_sect)).collect();
            syms.sort_by_key(|x| x.1);
            let idx = syms.iter().position(|(n, _, _)| want(n)).ok_or_else(|| format!("no existe la función {symbol}"))?;
            let (_, start, sect) = syms[idx].clone();
            let sections: Vec<_> = m.segments.sections().flatten().filter_map(Result::ok).map(|(s, _)| s).collect();
            let sec = sections.get(sect - 1).ok_or("sección inválida")?;
            let end = syms.iter().skip(idx + 1).find(|(_, a, s)| *a > start && *s == sect).map_or(sec.addr + sec.size, |x| x.1);
            let off = u64::from(sec.offset) + (start - sec.addr);
            let bytes = b.get(off as usize..(off + end - start) as usize).ok_or("función fuera del fichero")?.to_vec();
            Ok((arch, start, bytes))
        }
        _ => Err("formato no soportado (ELF o Mach-O fino)".into()),
    }
}

/// Normaliza instrucciones: mnemónico + forma de los operandos (sin
/// constantes de dirección, que cambian con el enlazado).
fn normalize(arch: Arch, bytes: &[u8]) -> Vec<String> {
    patch::disasm(arch, bytes, 0)
        .into_iter()
        .map(|l| {
            let t = l.split_once(": ").map_or(l.as_str(), |x| x.1).to_string();
            let re = regex::Regex::new(r"(?:0x[0-9a-fA-F]+|\$\+?-?0x[0-9a-fA-F]+|#-?0x[0-9a-fA-F]+|#-?\d+)").ok();
            match re {
                Some(r) => r.replace_all(&t, "IMM").into_owned(),
                None => t,
            }
        })
        .collect()
}

fn lcs(a: &[String], b: &[String]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    for x in a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y { prev[j] + 1 } else { cur[j].max(prev[j + 1]) };
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Compila `source` con `compile` (debe producir `object`) y compara la
/// función `symbol` con la del binario original.
pub fn byte_compare(original: &Path, original_symbol: &str, compile: &[String], object: &Path, symbol: Option<&str>) -> Result<Value, String> {
    let built = build(compile, None)?;
    let ob = std::fs::read(original).map_err(|e| format!("{}: {e}", original.display()))?;
    let cb = std::fs::read(object).map_err(|e| format!("{}: {e}", object.display()))?;
    let (aa, _, a) = function_bytes(&ob, original_symbol)?;
    let (ab, _, b) = function_bytes(&cb, symbol.unwrap_or(original_symbol))?;
    if aa != ab {
        return Err(format!("arquitecturas distintas: original {aa:?}, reconstrucción {ab:?}"));
    }
    let na = normalize(aa, &a);
    let nb = normalize(ab, &b);
    let common = lcs(&na, &nb);
    let sim = if na.is_empty() && nb.is_empty() { 1.0 } else { 2.0 * common as f64 / (na.len() + nb.len()) as f64 };
    let exact = a == b;
    let first_diff = na.iter().zip(nb.iter()).position(|(x, y)| x != y);
    Ok(json!({
        "verdict": if exact { "byte_exact" } else if (sim - 1.0).abs() < f64::EPSILON { "instruction_match" } else if sim >= 0.9 { "near_match" } else { "different" },
        "similarity": (sim * 1000.0).round() / 1000.0, "bytes_original": a.len(), "bytes_candidate": b.len(), "instructions_original": na.len(), "instructions_candidate": nb.len(),
        "first_different_instruction": first_diff.map(|i| json!({ "index": i, "original": na.get(i), "candidate": nb.get(i) })),
        "build": built,
        "note": "la comparación normaliza inmediatos y direcciones; flags del compilador distintos cambian el código aunque la lógica sea la misma",
    }))
}

/// Ruta de un compilador C disponible.
pub fn find_cc() -> Option<PathBuf> {
    ["cc", "clang", "gcc", "cl.exe"].iter().find_map(|n| {
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(n)).find(|x| x.is_file()))
    })
}
