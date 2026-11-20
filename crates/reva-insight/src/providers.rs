//! Proveedores externos (IDA, Ghidra, Hopper, Rizin, objdump): detección,
//! capacidades y ejecución acotada. Ninguno es obligatorio.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub env: &'static str,
    pub executables: &'static [&'static str],
    pub capabilities: &'static [&'static str],
    /// Comando headless de ejemplo ({bin}, {file}, {out}).
    pub headless: &'static str,
    pub install_hint: &'static str,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "ida",
        name: "IDA Pro",
        env: "REVA_IDA",
        executables: &["idat64", "idat", "ida64", "idat64.exe", "idat.exe"],
        capabilities: &["disassemble", "decompile", "xrefs", "types", "scripting"],
        headless: "{bin} -A -S\"export.py {out}\" -L{out}.log {file}",
        install_hint: "instala IDA Pro y define REVA_IDA con la ruta a idat64",
    },
    Provider {
        id: "ghidra",
        name: "Ghidra",
        env: "REVA_GHIDRA",
        executables: &["analyzeHeadless", "analyzeHeadless.bat"],
        capabilities: &["disassemble", "decompile", "xrefs", "types", "scripting"],
        headless: "{bin} {out} reva -import {file} -postScript ExportFunctions.java -deleteProject",
        install_hint: "instala Ghidra y define REVA_GHIDRA con la ruta a support/analyzeHeadless",
    },
    Provider {
        id: "hopper",
        name: "Hopper",
        env: "REVA_HOPPER",
        executables: &["hopper", "hopperv4", "Hopper Disassembler v4"],
        capabilities: &["disassemble", "decompile", "xrefs"],
        headless: "{bin} -e {file} -Y export.py",
        install_hint: "instala Hopper (macOS/Linux) y define REVA_HOPPER",
    },
    Provider {
        id: "rizin",
        name: "Rizin",
        env: "REVA_RIZIN",
        executables: &["rizin", "rizin.exe"],
        capabilities: &["disassemble", "xrefs", "functions"],
        headless: "{bin} -q -A -c \"aflj\" {file}",
        install_hint: "instala rizin (rizin.re) o define REVA_RIZIN",
    },
    Provider {
        id: "objdump",
        name: "GNU objdump / llvm-objdump",
        env: "REVA_OBJDUMP",
        executables: &["llvm-objdump", "objdump", "llvm-objdump.exe", "objdump.exe"],
        capabilities: &["disassemble"],
        headless: "{bin} -d --no-show-raw-insn {file}",
        install_hint: "instala binutils o LLVM (llvm-objdump) o define REVA_OBJDUMP",
    },
];

fn which_any(names: &[&str], env: &str) -> Option<PathBuf> {
    if let Ok(p) = std::env::var(env) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

pub fn find(id: &str) -> Option<(&'static Provider, Option<PathBuf>)> {
    PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .map(|p| (p, which_any(p.executables, p.env)))
}

pub fn list() -> Value {
    json!(PROVIDERS
        .iter()
        .map(|p| {
            let path = which_any(p.executables, p.env);
            json!({
                "id": p.id, "name": p.name, "available": path.is_some(), "path": path.map(|x| x.to_string_lossy().into_owned()),
                "capabilities": p.capabilities, "headless_command": p.headless, "env": p.env,
                "remediation": { "action": format!("install_{}", p.id), "hint": p.install_hint },
            })
        })
        .collect::<Vec<_>>())
}

/// Desensamblado con un proveedor que lo permite sin scripts (objdump, rizin).
pub fn disassemble(
    id: &str,
    file: &Path,
    symbol: Option<&str>,
    timeout: Duration,
    max_out: usize,
) -> Result<Value, String> {
    let (p, path) = find(id).ok_or_else(|| format!("proveedor desconocido: {id}"))?;
    let exe = path.ok_or_else(|| {
        format!(
            "provider_missing: {} no está instalado ({})",
            p.name, p.install_hint
        )
    })?;
    let f = file.to_string_lossy().into_owned();
    let args: Vec<String> = match id {
        "objdump" => {
            let mut a = vec!["-d".to_string(), "--no-show-raw-insn".to_string()];
            if let Some(s) = symbol {
                // llvm-objdump usa --disassemble-symbols; GNU objdump, --disassemble=
                let llvm = exe.file_name().is_some_and(|n| n.to_string_lossy().contains("llvm"));
                a.push(if llvm { format!("--disassemble-symbols={s}") } else { format!("--disassemble={s}") });
            }
            a.push(f);
            a
        }
        "rizin" => vec!["-q".into(), "-A".into(), "-c".into(), match symbol { Some(s) => format!("pdf @ {s}"), None => "aflj".into() }, f],
        _ => return Err(format!("capability_unavailable: {} necesita un script de exportación; usa el comando headless: {}", p.name, p.headless)),
    };
    let t0 = Instant::now();
    let mut child = Command::new(&exe)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("no se pudo ejecutar {}: {e}", exe.display()))?;
    let mut out = child.stdout.take().ok_or("sin stdout")?;
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut v = Vec::new();
        let _ = out.by_ref().take(max_out as u64).read_to_end(&mut v);
        v
    });
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                return Err(format!(
                    "resource_constraint: {} superó {}s",
                    p.name,
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let text = String::from_utf8_lossy(&reader.join().map_err(|_| "error de lectura".to_string())?)
        .into_owned();
    Ok(
        json!({ "provider": p.id, "path": exe.to_string_lossy(), "args": args, "output": text, "truncated": text.len() >= max_out, "seconds": t0.elapsed().as_secs_f32() }),
    )
}
