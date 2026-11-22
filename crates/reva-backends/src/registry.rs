//! Registro de herramientas externas: dónde buscarlas, cómo instalarlas y
//! cómo validarlas. Las gestionadas por Reva viven en `~/.reva/tools`.

use crate::exec;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub enum Install {
    /// Último release de GitHub: (repo, [(so, regex del asset)]).
    GitHub(&'static str, &'static [(&'static str, &'static str)]),
    /// URL directa por sistema operativo.
    Url(&'static [(&'static str, &'static str)]),
    /// Paquete de pip.
    Pip(&'static str),
    /// Comercial o con licencia: solo instrucciones (o descarga con aprobación).
    Manual(&'static str),
}

pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    /// provider | toolbox | runtime
    pub category: &'static str,
    pub env: &'static str,
    /// Nombres o rutas relativas dentro de la instalación.
    pub executables: &'static [&'static str],
    pub version_args: &'static [&'static str],
    pub install: Install,
    pub license: &'static str,
    pub capabilities: &'static [&'static str],
    pub hint: &'static str,
}

pub const TOOLS: &[Tool] = &[
    Tool { id: "ghidra", name: "Ghidra", category: "provider", env: "REVA_GHIDRA",
        executables: &["support/analyzeHeadless", "support/analyzeHeadless.bat", "analyzeHeadless", "analyzeHeadless.bat"],
        version_args: &[], install: Install::GitHub("NationalSecurityAgency/ghidra", &[("any", r"^ghidra_[\d.]+_PUBLIC_\d+\.zip$")]),
        license: "Apache-2.0", capabilities: &["disassemble", "decompile", "xrefs", "types", "strings", "dos16", "headless"],
        hint: "reva tools install ghidra (necesita Java 21+: reva tools install java)" },
    Tool { id: "java", name: "Java (JDK 21, Temurin)", category: "runtime", env: "REVA_JAVA",
        executables: &["bin/java", "bin/java.exe", "Contents/Home/bin/java", "java", "java.exe"],
        version_args: &["-version"],
        install: Install::Url(&[
            ("windows", "https://api.adoptium.net/v3/binary/latest/21/ga/windows/x64/jdk/hotspot/normal/eclipse"),
            ("linux", "https://api.adoptium.net/v3/binary/latest/21/ga/linux/{arch}/jdk/hotspot/normal/eclipse"),
            ("macos", "https://api.adoptium.net/v3/binary/latest/21/ga/mac/{arch}/jdk/hotspot/normal/eclipse"),
        ]),
        license: "GPL-2.0-CE", capabilities: &["runtime"], hint: "reva tools install java" },
    Tool { id: "ida", name: "IDA Pro / IDA Home", category: "provider", env: "REVA_IDA",
        executables: &["idat", "idat64", "idat.exe", "idat64.exe", "Contents/MacOS/idat", "Contents/MacOS/idat64"],
        version_args: &[], install: Install::Manual("https://hex-rays.com/ida-pro"),
        license: "comercial", capabilities: &["disassemble", "decompile", "xrefs", "types", "strings", "headless", "mcp_bridge"],
        hint: "instala IDA y define REVA_IDA con la ruta a idat; para el puente MCP, arranca el plugin MCP de IDA y define REVA_IDA_MCP_URL" },
    Tool { id: "hopper", name: "Hopper Disassembler", category: "provider", env: "REVA_HOPPER",
        executables: &["hopper", "Hopper", "bin/Hopper", "Contents/MacOS/hopper"],
        version_args: &[], install: Install::Manual("https://www.hopperapp.com/download.html"),
        license: "comercial (demo gratuita)", capabilities: &["disassemble", "decompile", "headless"],
        hint: "descarga Hopper (macOS/Linux) con tu aprobación desde hopperapp.com y define REVA_HOPPER" },
    Tool { id: "jeb", name: "JEB Decompiler", category: "provider", env: "REVA_JEB",
        executables: &["jeb_wincon.bat", "jeb_linux.sh", "jeb_macos.sh"],
        version_args: &[], install: Install::Manual("https://www.pnfsoftware.com/jeb/"),
        license: "comercial", capabilities: &["android", "decompile", "mcp_bridge"],
        hint: "arranca el servidor MCP de JEB y define REVA_JEB_MCP_URL" },
    Tool { id: "rizin", name: "Rizin", category: "provider", env: "REVA_RIZIN",
        executables: &["bin/rizin", "bin/rizin.exe", "rizin", "rizin.exe"], version_args: &["-v"],
        install: Install::GitHub("rizinorg/rizin", &[("windows", r"rizin-.*windows.*static.*\.zip$"), ("linux", r"rizin-.*static.*x86_64.*\.tar\.xz$"), ("macos", r"rizin-.*macos.*\.zip$")]),
        license: "LGPL-3.0", capabilities: &["disassemble", "xrefs", "functions"], hint: "reva tools install rizin" },
    Tool { id: "objdump", name: "GNU objdump / llvm-objdump", category: "provider", env: "REVA_OBJDUMP",
        executables: &["llvm-objdump", "objdump", "llvm-objdump.exe", "objdump.exe"], version_args: &["--version"],
        install: Install::Manual("https://www.gnu.org/software/binutils/ o https://llvm.org"),
        license: "GPL/Apache", capabilities: &["disassemble"], hint: "instala binutils o LLVM" },
    Tool { id: "jadx", name: "JADX", category: "toolbox", env: "REVA_JADX",
        executables: &["bin/jadx", "bin/jadx.bat", "jadx", "jadx.bat"], version_args: &["--version"],
        install: Install::GitHub("skylot/jadx", &[("any", r"^jadx-[\d.]+\.zip$")]),
        license: "Apache-2.0", capabilities: &["android", "decompile"], hint: "reva tools install jadx (necesita Java)" },
    Tool { id: "apktool", name: "Apktool", category: "toolbox", env: "REVA_APKTOOL",
        executables: &["apktool", "apktool.bat", "apktool.cmd"], version_args: &["--version"],
        install: Install::GitHub("iBotPeaches/Apktool", &[("any", r"^apktool_[\d.]+\.jar$")]),
        license: "Apache-2.0", capabilities: &["android", "resources"], hint: "reva tools install apktool (necesita Java)" },
    Tool { id: "adb", name: "Android platform-tools (adb)", category: "toolbox", env: "REVA_ADB",
        executables: &["platform-tools/adb", "platform-tools/adb.exe", "adb", "adb.exe"], version_args: &["version"],
        install: Install::Url(&[
            ("windows", "https://dl.google.com/android/repository/platform-tools-latest-windows.zip"),
            ("linux", "https://dl.google.com/android/repository/platform-tools-latest-linux.zip"),
            ("macos", "https://dl.google.com/android/repository/platform-tools-latest-darwin.zip"),
        ]),
        license: "Apache-2.0", capabilities: &["android", "devices"], hint: "reva tools install adb" },
    Tool { id: "wabt", name: "WABT (wasm2wat, wasm-validate)", category: "toolbox", env: "REVA_WABT",
        executables: &["bin/wasm2wat", "bin/wasm2wat.exe", "wasm2wat", "wasm2wat.exe"], version_args: &["--version"],
        install: Install::GitHub("WebAssembly/wabt", &[("windows", r"wabt-[\d.]+-windows.*\.tar\.gz$"), ("linux", r"wabt-[\d.]+-(ubuntu|linux).*\.tar\.gz$"), ("macos", r"wabt-[\d.]+-macos.*\.tar\.gz$")]),
        license: "Apache-2.0", capabilities: &["wasm"], hint: "reva tools install wabt" },
    Tool { id: "frida", name: "Frida (frida-tools)", category: "runtime", env: "REVA_FRIDA",
        executables: &["frida", "frida.exe"], version_args: &["--version"], install: Install::Pip("frida-tools"),
        license: "wxWindows", capabilities: &["dynamic", "hooks"], hint: "reva tools install frida (pip)" },
    Tool { id: "pwntools", name: "pwntools (checksec)", category: "toolbox", env: "REVA_PWN",
        executables: &["pwn", "checksec", "pwn.exe"], version_args: &["version"], install: Install::Pip("pwntools"),
        license: "MIT", capabilities: &["hardening", "exploit-dev"], hint: "reva tools install pwntools (pip)" },
    Tool { id: "unblob", name: "unblob", category: "toolbox", env: "REVA_UNBLOB",
        executables: &["unblob"], version_args: &["--version"], install: Install::Pip("unblob"),
        license: "MIT", capabilities: &["firmware", "extract"], hint: "reva tools install unblob (pip; Linux/macOS)" },
    Tool { id: "binwalk", name: "Binwalk", category: "toolbox", env: "REVA_BINWALK",
        executables: &["binwalk", "binwalk.exe"], version_args: &["--help"],
        install: Install::Manual("https://github.com/ReFirmLabs/binwalk (cargo install binwalk)"),
        license: "MIT", capabilities: &["firmware", "extract"], hint: "cargo install binwalk" },
    Tool { id: "tshark", name: "TShark / capinfos (Wireshark)", category: "toolbox", env: "REVA_TSHARK",
        executables: &["tshark", "tshark.exe"], version_args: &["--version"], install: Install::Manual("https://www.wireshark.org/download.html"),
        license: "GPL-2.0", capabilities: &["pcap"], hint: "instala Wireshark (incluye tshark y capinfos)" },
    Tool { id: "sigrok", name: "sigrok-cli", category: "toolbox", env: "REVA_SIGROK",
        executables: &["sigrok-cli", "sigrok-cli.exe"], version_args: &["--version"], install: Install::Manual("https://sigrok.org/wiki/Downloads"),
        license: "GPL-3.0", capabilities: &["logic"], hint: "instala sigrok-cli" },
];

pub fn get(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.id == id)
}

/// ~/.reva (o REVA_HOME).
pub fn reva_home() -> PathBuf {
    if let Ok(h) = std::env::var("REVA_HOME") {
        return PathBuf::from(h);
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".reva")
}

pub fn tools_dir() -> PathBuf {
    reva_home().join("tools")
}

pub fn manifest() -> Map<String, Value> {
    std::fs::read_to_string(tools_dir().join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

pub fn save_manifest(m: &Map<String, Value>) -> Result<(), String> {
    std::fs::create_dir_all(tools_dir()).map_err(|e| e.to_string())?;
    std::fs::write(
        tools_dir().join("manifest.json"),
        serde_json::to_string_pretty(m).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())
}

/// Busca uno de `names` (rutas relativas) bajo `dir` hasta `depth` niveles.
pub fn find_in(dir: &Path, names: &[&str], depth: usize) -> Option<PathBuf> {
    for n in names {
        let p = dir.join(n);
        if p.is_file() {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subs.sort();
    subs.reverse(); // versiones más nuevas primero
    subs.into_iter().find_map(|s| find_in(&s, names, depth - 1))
}

fn known_dirs(id: &str) -> Vec<PathBuf> {
    let home = PathBuf::from(
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_default(),
    );
    let mut v = Vec::new();
    let glob_parent = |parent: &Path, prefix: &str, v: &mut Vec<PathBuf>| {
        if let Ok(rd) = std::fs::read_dir(parent) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.starts_with(prefix) && e.path().is_dir() {
                    v.push(e.path());
                }
            }
        }
    };
    let roots: Vec<PathBuf> = if cfg!(windows) {
        vec![
            PathBuf::from(r"C:\"),
            PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())),
            home.clone(),
            home.join("Desktop"),
            home.join("Downloads"),
            home.join("Tools"),
        ]
    } else if cfg!(target_os = "macos") {
        vec![PathBuf::from("/Applications"), home.clone(), home.join("Downloads"), PathBuf::from("/opt")]
    } else {
        vec![PathBuf::from("/opt"), home.clone(), home.join("Downloads"), PathBuf::from("/usr/local"), PathBuf::from("/usr/share")]
    };
    let prefix = match id {
        "ghidra" => "ghidra",
        "ida" => "ida",
        "hopper" => "hopper",
        "jeb" => "jeb",
        "java" => "jdk",
        _ => return v,
    };
    for r in roots {
        glob_parent(&r, prefix, &mut v);
    }
    if id == "java" {
        if let Ok(jh) = std::env::var("JAVA_HOME") {
            v.insert(0, PathBuf::from(jh));
        }
        for p in ["/usr/lib/jvm", "/Library/Java/JavaVirtualMachines", r"C:\Program Files\Eclipse Adoptium", r"C:\Program Files\Java", r"C:\Program Files\Microsoft"] {
            glob_parent(Path::new(p), "", &mut v);
        }
    }
    if id == "hopper" {
        v.push(PathBuf::from("/Applications/Hopper Disassembler v4.app"));
        v.push(PathBuf::from("/Applications/Hopper Disassembler.app"));
        v.push(PathBuf::from("/opt/hopper-v4"));
    }
    v
}

/// Localiza una herramienta: variable de entorno, gestionada por Reva,
/// PATH y carpetas habituales. Devuelve (ruta, origen).
pub fn locate(t: &Tool) -> Option<(PathBuf, &'static str)> {
    if let Ok(p) = std::env::var(t.env) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some((p, "env"));
        }
        if p.is_dir() {
            if let Some(x) = find_in(&p, t.executables, 3) {
                return Some((x, "env"));
            }
        }
    }
    if let Some(e) = manifest().get(t.id).and_then(|m| m["executable"].as_str()) {
        let p = PathBuf::from(e);
        if p.is_file() {
            return Some((p, "managed"));
        }
    }
    let managed = tools_dir().join(t.id);
    if managed.is_dir() {
        if let Some(x) = find_in(&managed, t.executables, 4) {
            return Some((x, "managed"));
        }
    }
    for n in t.executables.iter().filter(|n| !n.contains('/')) {
        let base = n.trim_end_matches(".exe").trim_end_matches(".bat").trim_end_matches(".cmd");
        if let Some(p) = exec::which(base).or_else(|| exec::which(n)) {
            // en el PATH, "java" puede ser un stub de macOS sin JDK: lo valida doctor
            return Some((p, "path"));
        }
    }
    for d in known_dirs(t.id) {
        if let Some(x) = find_in(&d, t.executables, 3) {
            return Some((x, "known_location"));
        }
    }
    None
}

/// Versión (primera línea útil de `version_args`).
pub fn version(t: &Tool, exe: &Path) -> Option<String> {
    if t.version_args.is_empty() {
        return None;
    }
    let args: Vec<String> = t.version_args.iter().map(|s| s.to_string()).collect();
    let o = exec::run(exe, &args, None, &[], Duration::from_secs(20), 64 << 10).ok()?;
    let text = if o.stdout.trim().is_empty() { o.stderr } else { o.stdout };
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("Picked up"))
        .map(|l| l.chars().take(160).collect())
}

pub fn os_key() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn describe(t: &Tool) -> Value {
    let loc = locate(t);
    let install = match t.install {
        Install::GitHub(repo, _) => json!({ "method": "github_release", "repo": repo }),
        Install::Url(_) => json!({ "method": "download" }),
        Install::Pip(p) => json!({ "method": "pip", "package": p }),
        Install::Manual(u) => json!({ "method": "manual", "url": u }),
    };
    json!({
        "id": t.id, "name": t.name, "category": t.category, "license": t.license, "capabilities": t.capabilities,
        "available": loc.is_some(), "path": loc.as_ref().map(|(p, _)| p.to_string_lossy().into_owned()), "source": loc.as_ref().map(|(_, s)| *s),
        "env": t.env, "install": install,
        "remediation": if loc.is_none() { json!({ "action": format!("install_{}", t.id), "hint": t.hint }) } else { Value::Null },
    })
}

pub fn list() -> Value {
    json!(TOOLS.iter().map(describe).collect::<Vec<_>>())
}
