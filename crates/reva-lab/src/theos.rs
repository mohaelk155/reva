//! Generador de proyectos Theos/Logos a partir de clases y métodos ObjC
//! (con su type encoding): Tweak.x con %hook tipados que registran
//! argumentos y retorno (o lo fuerzan), Makefile (rootful/rootless), control
//! y el plist de filtro. También un script de Frida equivalente.

use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct Method {
    pub selector: String,
    /// Type encoding ObjC (p. ej. `B24@0:8@16`). Sin él, se asume `id`.
    #[serde(default)]
    pub types: String,
    #[serde(default)]
    pub class_method: bool,
    /// Valor de retorno forzado (p. ej. "YES", "1", "nil").
    pub force_return: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Hook {
    pub class: String,
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TweakSpec {
    pub name: String,
    pub bundle_id: Option<String>,
    /// Bundles a inyectar (filtro de MobileSubstrate).
    pub filter_bundles: Vec<String>,
    pub hooks: Vec<Hook>,
    #[serde(default = "default_scheme")]
    pub scheme: String,
    pub author: Option<String>,
    pub min_ios: Option<String>,
}

fn default_scheme() -> String {
    "rootless".into()
}

/// Un tipo del type encoding → (tipo C, especificador de NSLog).
fn ctype(enc: &str) -> (String, &'static str) {
    let e = enc.trim_start_matches(['r', 'n', 'N', 'o', 'O', 'R', 'V']);
    match e.chars().next() {
        Some('@') => ("id".into(), "%@"),
        Some('#') => ("Class".into(), "%@"),
        Some(':') => ("SEL".into(), "%@"),
        Some('c') => ("char".into(), "%d"),
        Some('C') => ("unsigned char".into(), "%u"),
        Some('B') => ("BOOL".into(), "%d"),
        Some('s') => ("short".into(), "%d"),
        Some('S') => ("unsigned short".into(), "%u"),
        Some('i') => ("int".into(), "%d"),
        Some('I') => ("unsigned int".into(), "%u"),
        Some('l') => ("long".into(), "%ld"),
        Some('L') => ("unsigned long".into(), "%lu"),
        Some('q') => ("long long".into(), "%lld"),
        Some('Q') => ("unsigned long long".into(), "%llu"),
        Some('f') => ("float".into(), "%f"),
        Some('d') => ("double".into(), "%f"),
        Some('v') => ("void".into(), ""),
        Some('*') => ("char *".into(), "%s"),
        Some('^') => {
            let inner = ctype(&e[1..]).0;
            (if inner == "void" { "void *".into() } else { format!("{inner} *") }, "%p")
        }
        Some('{') => {
            let name = e[1..].split(['=', '}']).next().unwrap_or("").to_string();
            (if name.is_empty() || name == "?" { "struct {}".into() } else { name }, "")
        }
        _ => ("id".into(), "%@"),
    }
}

/// Divide un type encoding en tipos (quitando los offsets numéricos).
pub fn split_types(enc: &str) -> Vec<String> {
    let mut out = Vec::new();
    let c: Vec<char> = enc.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        while i < c.len() && "rnNoORV".contains(c[i]) {
            i += 1;
        }
        if i >= c.len() {
            break;
        }
        match c[i] {
            '{' | '(' | '[' => {
                let (open, close) = match c[i] { '{' => ('{', '}'), '(' => ('(', ')'), _ => ('[', ']') };
                let mut depth = 0;
                while i < c.len() {
                    if c[i] == open {
                        depth += 1;
                    } else if c[i] == close {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
            }
            '^' => {
                i += 1;
                if i < c.len() && c[i] == '{' {
                    let mut depth = 0;
                    while i < c.len() {
                        if c[i] == '{' {
                            depth += 1;
                        } else if c[i] == '}' {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            '@' => {
                i += 1;
                if i < c.len() && c[i] == '"' {
                    i += 1;
                    while i < c.len() && c[i] != '"' {
                        i += 1;
                    }
                    i += 1;
                } else if i < c.len() && c[i] == '?' {
                    i += 1;
                }
            }
            _ => i += 1,
        }
        out.push(c[start..i].iter().collect());
        while i < c.len() && (c[i].is_ascii_digit() || c[i] == '-') {
            i += 1;
        }
    }
    out
}

fn method_decl(m: &Method) -> (String, String, Vec<(String, String, &'static str)>, &'static str) {
    let types = split_types(&m.types);
    let (ret, ret_fmt) = types.first().map_or(("id".to_string(), "%@"), |t| ctype(t));
    // tipos de los argumentos (tras self y _cmd)
    let arg_types: Vec<(String, &'static str)> = types.iter().skip(3).map(|t| ctype(t)).collect();
    let parts: Vec<&str> = m.selector.split(':').collect();
    let nargs = m.selector.matches(':').count();
    let mut decl = format!("{} ({ret})", if m.class_method { "+" } else { "-" });
    let mut args = Vec::new();
    if nargs == 0 {
        decl.push_str(&m.selector);
    } else {
        for (k, p) in parts.iter().take(nargs).enumerate() {
            let (t, f) = arg_types.get(k).cloned().unwrap_or(("id".into(), "%@"));
            let name = format!("arg{}", k + 1);
            decl.push_str(&format!("{}{p}:({t}){name}", if k > 0 { " " } else { "" }));
            args.push((name, t, f));
        }
    }
    (decl, ret, args, ret_fmt)
}

fn fmt_arg(name: &str, t: &str, f: &str) -> (String, String) {
    match f {
        "" => ("<{}>".to_string().replace("{}", t), String::new()),
        "%@" if t == "SEL" => ("%@".into(), format!("NSStringFromSelector({name})")),
        "%f" => ("%f".into(), format!("(double){name}")),
        _ => (f.into(), name.into()),
    }
}

/// Genera Tweak.x.
pub fn tweak_x(spec: &TweakSpec) -> String {
    let mut s = format!("// {} — generado por Reva a partir del binario analizado.\n// Revisa los tipos antes de compilar: vienen del type encoding ObjC.\n\n#import <Foundation/Foundation.h>\n\n#define RLog(fmt, ...) NSLog(@\"[{}] \" fmt, ##__VA_ARGS__)\n\n", spec.name, spec.name);
    for h in &spec.hooks {
        s.push_str(&format!("%hook {}\n\n", h.class));
        for m in &h.methods {
            let (decl, ret, args, ret_fmt) = method_decl(m);
            s.push_str(&format!("{decl} {{\n"));
            let mut fmt = format!("{}[%@ {}]", if m.class_method { "+" } else { "-" }, m.selector);
            let mut vals = vec!["NSStringFromClass([self class])".to_string()];
            for (n, t, f) in &args {
                let (ff, v) = fmt_arg(n, t, f);
                fmt.push_str(&format!(" {n}={ff}"));
                if !v.is_empty() {
                    vals.push(v);
                }
            }
            s.push_str(&format!("    RLog(@\"{fmt}\", {});\n", vals.join(", ")));
            if ret == "void" {
                s.push_str("    %orig;\n");
            } else if let Some(fr) = &m.force_return {
                s.push_str(&format!("    {ret} r = %orig;\n    RLog(@\"  original: {}\"{});\n    return ({ret}){fr};\n", if ret_fmt.is_empty() { "<valor>" } else { ret_fmt }, if ret_fmt.is_empty() { String::new() } else { format!(", {}", if ret_fmt == "%f" { "(double)r" } else { "r" }) }));
            } else {
                s.push_str(&format!("    {ret} r = %orig;\n"));
                if !ret_fmt.is_empty() {
                    s.push_str(&format!("    RLog(@\"  -> {ret_fmt}\", {});\n", if ret_fmt == "%f" { "(double)r" } else { "r" }));
                }
                s.push_str("    return r;\n");
            }
            s.push_str("}\n\n");
        }
        s.push_str("%end\n\n");
    }
    s.push_str("%ctor {\n    RLog(@\"cargado en %@\", [[NSBundle mainBundle] bundleIdentifier]);\n}\n");
    s
}

/// Escribe el proyecto Theos completo en `dir`.
pub fn write_project(spec: &TweakSpec, dir: &Path) -> Result<Value, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = spec.name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>();
    if name.is_empty() {
        return Err("invalid_request: nombre de tweak vacío".into());
    }
    let pkg = spec.bundle_id.clone().unwrap_or_else(|| format!("com.reva.{}", name.to_lowercase()));
    let min = spec.min_ios.clone().unwrap_or_else(|| "15.0".into());
    let rootless = spec.scheme == "rootless";
    let roothide = spec.scheme == "roothide";
    let makefile = format!(
        "TARGET := iphone:clang:latest:{min}\nARCHS = arm64 arm64e\n{}INSTALL_TARGET_PROCESSES = {}\n\ninclude $(THEOS)/makefiles/common.mk\n\nTWEAK_NAME = {name}\n{name}_FILES = Tweak.x\n{name}_CFLAGS = -fobjc-arc\n\ninclude $(THEOS_MAKE_PATH)/tweak.mk\n",
        if rootless { "THEOS_PACKAGE_SCHEME = rootless\n" } else if roothide { "THEOS_PACKAGE_SCHEME = roothide\n" } else { "" },
        if spec.filter_bundles.iter().any(|b| b == "com.apple.springboard") { "SpringBoard" } else { "" }
    );
    let control = format!(
        "Package: {pkg}\nName: {}\nVersion: 0.0.1\nArchitecture: {}\nDescription: Tweak generado por Reva\nMaintainer: {a}\nAuthor: {a}\nSection: Tweaks\nDepends: mobilesubstrate (>= 0.9.5000), firmware (>= {min})\n",
        spec.name,
        if rootless { "iphoneos-arm64" } else if roothide { "iphoneos-arm64e" } else { "iphoneos-arm" },
        a = spec.author.clone().unwrap_or_else(|| "Reva".into())
    );
    let bundles: String = spec.filter_bundles.iter().map(|b| format!("\"{b}\"")).collect::<Vec<_>>().join(", ");
    let filter = format!("{{ Filter = {{ Bundles = ( {bundles} ); }}; }}\n");
    let tweak = tweak_x(spec);
    let frida = frida_script(spec);
    for (f, c) in [("Makefile", makefile.as_str()), ("control", control.as_str()), (&format!("{name}.plist") as &str, filter.as_str()), ("Tweak.x", tweak.as_str()), ("hooks.frida.js", frida.as_str())] {
        std::fs::write(dir.join(f), c).map_err(|e| format!("{f}: {e}"))?;
    }
    Ok(json!({
        "dir": dir.to_string_lossy(), "tweak": name, "package": pkg, "scheme": spec.scheme,
        "files": ["Makefile", "control", format!("{name}.plist"), "Tweak.x", "hooks.frida.js"],
        "hooks": spec.hooks.iter().map(|h| json!({ "class": h.class, "methods": h.methods.iter().map(|m| method_decl(m).0).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "build": "cd <dir> && make package (requiere THEOS); para probar sin compilar: frida -U -n <App> -l hooks.frida.js",
    }))
}

/// Script de Frida equivalente (para probar los hooks sin compilar).
pub fn frida_script(spec: &TweakSpec) -> String {
    let mut s = String::from("// Generado por Reva: mismos hooks que Tweak.x, para probarlos con Frida.\n");
    for h in &spec.hooks {
        for m in &h.methods {
            let n = m.selector.matches(':').count();
            let key = format!("{} {}", if m.class_method { "+" } else { "-" }, m.selector);
            s.push_str(&format!(
                "try {{ Interceptor.attach(ObjC.classes[{c:?}][{k:?}].implementation, {{\n  onEnter(a) {{ const args = []; for (let i = 0; i < {n}; i++) {{ try {{ args.push(new ObjC.Object(a[i + 2]).toString()); }} catch (e) {{ args.push(a[i + 2].toString()); }} }} console.log('{k} ' + JSON.stringify(args)); }},\n  onLeave(r) {{ console.log('  -> ' + r);{} }} }}); }} catch (e) {{ console.log('no se pudo hookear {k}: ' + e); }}\n",
                if m.force_return.is_some() { format!(" r.replace(ptr({}));", match m.force_return.as_deref() { Some("YES") | Some("true") => "1", Some("NO") | Some("false") | Some("nil") => "0", Some(v) => v, None => "0" }) } else { String::new() },
                c = h.class,
                k = key
            ));
        }
    }
    s
}
