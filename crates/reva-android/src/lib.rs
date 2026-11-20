//! Análisis de aplicaciones Android: APK (o DEX suelto) → manifiesto,
//! firma, DEX (clases, métodos, llamadas, cadenas), APIs sensibles,
//! librerías nativas/JNI, frameworks y secretos. JADX es opcional.
// Las unidades de código Dalvik se indexan tras comprobar longitudes; la
// robustez frente a entradas corruptas se prueba en tests/android.rs.
#![allow(clippy::indexing_slicing)]

pub mod dex;
pub mod jadx;

use dex::{java_name, Dex};
use reva_artifacts::util::{is_zip, read_zip};
use reva_artifacts::{Input, Kind, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// APIs sensibles: (prefijo de referencia de método, categoría, descripción).
pub const SENSITIVE: &[(&str, &str, &str)] = &[
    (
        "Ljavax/crypto/Cipher;->getInstance",
        "crypto",
        "cifrado simétrico/asimétrico",
    ),
    (
        "Ljava/security/MessageDigest;->getInstance",
        "crypto",
        "hash",
    ),
    (
        "Ljavax/crypto/spec/SecretKeySpec;-><init>",
        "crypto",
        "clave construida en código",
    ),
    (
        "Ljava/net/URL;->openConnection",
        "network",
        "conexión HTTP(S) directa",
    ),
    ("Lokhttp3/OkHttpClient", "network", "cliente OkHttp"),
    (
        "Lokhttp3/CertificatePinner",
        "tls_pinning",
        "pinning de certificados (OkHttp)",
    ),
    (
        "Ljavax/net/ssl/HttpsURLConnection;->setHostnameVerifier",
        "tls",
        "verificador de hostname personalizado",
    ),
    (
        "Ljavax/net/ssl/SSLContext;->init",
        "tls",
        "TrustManager personalizado",
    ),
    (
        "Landroid/webkit/WebView;->loadUrl",
        "webview",
        "carga de URL en WebView",
    ),
    (
        "Landroid/webkit/WebView;->addJavascriptInterface",
        "webview",
        "puente JS→Java",
    ),
    (
        "Landroid/webkit/WebSettings;->setJavaScriptEnabled",
        "webview",
        "JavaScript habilitado",
    ),
    ("Ljava/lang/Runtime;->exec", "exec", "ejecución de comandos"),
    (
        "Ljava/lang/ProcessBuilder;-><init>",
        "exec",
        "ejecución de procesos",
    ),
    (
        "Ljava/lang/System;->loadLibrary",
        "native",
        "carga de librería nativa (JNI)",
    ),
    (
        "Ljava/lang/System;->load(",
        "native",
        "carga de librería nativa por ruta",
    ),
    (
        "Ldalvik/system/DexClassLoader;-><init>",
        "dynamic_code",
        "carga dinámica de DEX",
    ),
    (
        "Ldalvik/system/InMemoryDexClassLoader;-><init>",
        "dynamic_code",
        "DEX en memoria",
    ),
    (
        "Ljava/lang/reflect/Method;->invoke",
        "reflection",
        "invocación por reflexión",
    ),
    (
        "Ljava/lang/Class;->forName",
        "reflection",
        "carga de clase por nombre",
    ),
    (
        "Landroid/telephony/TelephonyManager;->getDeviceId",
        "identifiers",
        "IMEI/ID de dispositivo",
    ),
    (
        "Landroid/telephony/TelephonyManager;->getSubscriberId",
        "identifiers",
        "IMSI",
    ),
    (
        "Landroid/provider/Settings$Secure;->getString",
        "identifiers",
        "ANDROID_ID u otros ajustes",
    ),
    (
        "Landroid/location/LocationManager;->",
        "location",
        "ubicación",
    ),
    (
        "Landroid/telephony/SmsManager;->sendTextMessage",
        "sms",
        "envío de SMS",
    ),
    (
        "Landroid/content/ClipboardManager;->getPrimaryClip",
        "clipboard",
        "lectura del portapapeles",
    ),
    ("Landroid/hardware/Camera;->open", "camera", "cámara"),
    (
        "Landroid/media/AudioRecord;-><init>",
        "microphone",
        "grabación de audio",
    ),
    (
        "Landroid/os/Debug;->isDebuggerConnected",
        "anti_debug",
        "detección de depurador",
    ),
    (
        "Landroid/content/pm/PackageManager;->getInstalledPackages",
        "inventory",
        "lista de apps instaladas",
    ),
    (
        "Landroid/app/admin/DevicePolicyManager;->",
        "device_admin",
        "administración del dispositivo",
    ),
    (
        "Landroid/accessibilityservice/AccessibilityService",
        "accessibility",
        "servicio de accesibilidad",
    ),
    (
        "Landroid/content/Context;->openFileOutput",
        "storage",
        "escritura en almacenamiento interno",
    ),
    (
        "Landroid/content/SharedPreferences$Editor;->putString",
        "storage",
        "preferencias compartidas",
    ),
    (
        "Landroid/database/sqlite/SQLiteDatabase;->rawQuery",
        "sql",
        "SQL crudo",
    ),
    ("Landroid/util/Log;->", "logging", "logcat"),
    ("Lcom/google/firebase/", "sdk", "Firebase"),
];

const ROOT_STRINGS: &[&str] = &[
    "/system/xbin/su",
    "/system/bin/su",
    "Superuser.apk",
    "com.topjohnwu.magisk",
    "test-keys",
    "/sbin/su",
    "frida-server",
    "27042",
    "xposed",
    "su",
];

/// Frameworks por ficheros del APK.
fn frameworks(names: &[String]) -> Vec<(&'static str, String)> {
    let has = |p: &dyn Fn(&str) -> bool| names.iter().find(|n| p(n)).cloned();
    let mut v = Vec::new();
    type Check = (&'static str, Box<dyn Fn(&str) -> bool>);
    let checks: Vec<Check> = vec![
        ("Flutter", Box::new(|n: &str| n.ends_with("/libflutter.so"))),
        (
            "React Native",
            Box::new(|n: &str| {
                n.ends_with("index.android.bundle") || n.ends_with("libreactnativejni.so")
            }),
        ),
        ("Hermes", Box::new(|n: &str| n.ends_with("libhermes.so"))),
        (
            "Xamarin/.NET MAUI",
            Box::new(|n: &str| n.ends_with("libmonodroid.so") || n.starts_with("assemblies/")),
        ),
        ("Unity", Box::new(|n: &str| n.ends_with("libunity.so"))),
        (
            "Unity IL2CPP",
            Box::new(|n: &str| n.ends_with("global-metadata.dat")),
        ),
        (
            "Cordova/Ionic",
            Box::new(|n: &str| {
                n.starts_with("assets/www/")
                    && (n.ends_with("cordova.js") || n.ends_with("index.html"))
            }),
        ),
        (
            "Capacitor",
            Box::new(|n: &str| n.contains("capacitor.config.json")),
        ),
        (
            "Godot",
            Box::new(|n: &str| n.ends_with("libgodot_android.so") || n.ends_with(".pck")),
        ),
        (
            "Kotlin",
            Box::new(|n: &str| n.starts_with("kotlin/") || n.ends_with(".kotlin_builtins")),
        ),
        (
            "Jetpack Compose",
            Box::new(|n: &str| n.contains("androidx.compose")),
        ),
    ];
    for (name, f) in checks {
        if let Some(n) = has(&*f) {
            v.push((name, n));
        }
    }
    v
}

fn secrets(s: &str) -> Option<&'static str> {
    let b = s.as_bytes();
    if s.starts_with("AIza") && s.len() == 39 {
        Some("google_api_key")
    } else if s.starts_with("AKIA")
        && s.len() == 20
        && b.iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        Some("aws_access_key")
    } else if s.starts_with("sk_live_") || s.starts_with("rk_live_") {
        Some("stripe_secret")
    } else if s.starts_with("ghp_") && s.len() >= 36 {
        Some("github_token")
    } else if s.starts_with("xox") && s.len() > 20 && s.contains('-') {
        Some("slack_token")
    } else if s.starts_with("-----BEGIN") && s.contains("PRIVATE KEY") {
        Some("private_key")
    } else if s.starts_with("eyJ") && s.matches('.').count() == 2 && s.len() > 40 {
        Some("jwt")
    } else {
        None
    }
}

pub struct DexFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// DEX contenidos en un APK (o el propio fichero si es un DEX).
pub fn dex_files(b: &[u8]) -> Result<Vec<DexFile>, String> {
    if dex::is_dex(b) {
        return Ok(vec![DexFile {
            name: "classes.dex".into(),
            bytes: b.to_vec(),
        }]);
    }
    let files = read_zip(
        b,
        &|n| n.starts_with("classes") && n.ends_with(".dex") && !n.contains('/'),
        256 << 20,
    )?;
    let mut v: Vec<DexFile> = files
        .into_iter()
        .filter_map(|f| {
            f.data.map(|d| DexFile {
                name: f.name,
                bytes: d,
            })
        })
        .collect();
    v.sort_by_key(|d| {
        d.name
            .trim_start_matches("classes")
            .trim_end_matches(".dex")
            .parse::<u32>()
            .unwrap_or(1)
    });
    Ok(v)
}

/// Información de un método localizado.
pub struct Found {
    pub dex: usize,
    pub class: String,
    pub method: String,
    pub access: u32,
    pub code_off: u32,
}

/// Busca métodos por subcadena de `Lclase;->nombre(proto)` o por nombre Java (`com.x.Y.metodo`).
pub fn find_methods(dexes: &[DexFile], query: &str, max: usize) -> Vec<Found> {
    let q = query.trim();
    let qj = q.replace('.', "/");
    let mut out = Vec::new();
    for (k, f) in dexes.iter().enumerate() {
        let Ok(d) = Dex::parse(&f.bytes) else {
            continue;
        };
        for c in &d.classes {
            let cname = d.type_desc(c.class);
            let (_, ms) = d.class_methods(c);
            for m in ms {
                let r = d.method_ref(m.idx);
                let simple = format!(
                    "{}/{}",
                    cname.trim_start_matches('L').trim_end_matches(';'),
                    r.split("->")
                        .nth(1)
                        .unwrap_or("")
                        .split('(')
                        .next()
                        .unwrap_or("")
                );
                if r.contains(q) || simple.ends_with(&qj) || simple.contains(&qj) {
                    out.push(Found {
                        dex: k,
                        class: cname.clone(),
                        method: r,
                        access: m.access,
                        code_off: m.code_off,
                    });
                    if out.len() >= max {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Detalle de un método: desensamblado, llamadas, cadenas, campos.
pub fn method_detail(dexes: &[DexFile], f: &Found, max_ins: usize) -> Value {
    let Some(df) = dexes.get(f.dex) else {
        return Value::Null;
    };
    let Ok(d) = Dex::parse(&df.bytes) else {
        return Value::Null;
    };
    let Some((regs, ins, outs, tries, code)) = d.code(f.code_off) else {
        return json!({ "method": f.method, "access": dex::access(f.access, true), "dex": df.name, "body": null, "note": if f.access & 0x100 != 0 { "método native (implementado en JNI)" } else { "sin código (abstracto)" } });
    };
    let (insns, complete) = dex::disasm(&d, code, max_ins);
    let (r, _) = dex::refs(code);
    let text: String = insns
        .iter()
        .map(|i| format!("{:04x}: {} {}\n", i.offset / 2, i.op, i.args))
        .collect();
    json!({
        "method": f.method, "class": java_name(&f.class), "dex": df.name, "access": dex::access(f.access, true), "code_offset": f.code_off,
        "registers": regs, "ins": ins, "outs": outs, "tries": tries, "complete": complete, "text": text,
        "calls": r.calls.iter().map(|&i| d.method_ref(i)).collect::<Vec<_>>(),
        "strings": r.strings.iter().map(|&i| d.string(i)).collect::<Vec<_>>(),
        "fields": r.fields.iter().map(|&i| d.field_ref(i)).collect::<Vec<_>>(),
        "types": r.types.iter().map(|&i| d.type_desc(i)).collect::<Vec<_>>(),
    })
}

/// Aristas de llamada (origen → destino) de todos los DEX.
pub fn call_edges(dexes: &[DexFile], max: usize) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for f in dexes {
        let Ok(d) = Dex::parse(&f.bytes) else {
            continue;
        };
        for c in &d.classes {
            let (_, ms) = d.class_methods(c);
            for m in ms {
                let Some((_, _, _, _, code)) = d.code(m.code_off) else {
                    continue;
                };
                let from = d.method_ref(m.idx);
                let (r, _) = dex::refs(code);
                for t in r.calls {
                    out.push((from.clone(), d.method_ref(t)));
                    if out.len() >= max {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Análisis completo.
pub fn analyze(i: &Input, app_prefix_hint: Option<&str>) -> Result<Report, String> {
    let b = &i.bytes;
    let mut rep = Report::new("android_apk", "", Value::Null);
    let is_apk = is_zip(b);
    if !is_apk && !dex::is_dex(b) {
        return Err("no es un APK/AAB ni un DEX".into());
    }
    let mut out = json!({});
    if is_apk {
        let entries = read_zip(b, &|_| false, 0)?;
        let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        if let Ok(r) = reva_artifacts::axml::inspect(i) {
            out["manifest"] = r.data["manifest"].clone();
            out["resources"] = json!({ "locales": r.data["resources"]["locales"], "packages": r.data["resources"]["packages"].as_array().map(|p| p.iter().map(|x| x["name"].clone()).collect::<Vec<_>>()) });
        }
        if let Ok(s) = reva_artifacts::apksig::inspect(i) {
            out["signature"] = json!({ "schemes": s.data["schemes"], "signer": s.data["signer_certificate"]["subject"], "sha256": s.data["signer_certificate"]["sha256"] });
        }
        let natives: Vec<Value> = entries
            .iter()
            .filter(|e| e.name.starts_with("lib/") && e.name.ends_with(".so"))
            .map(|e| json!({ "path": e.name, "abi": e.name.split('/').nth(1), "size": e.size }))
            .collect();
        out["native_libraries"] = json!(natives);
        out["frameworks"] = json!(frameworks(&names)
            .into_iter()
            .map(|(n, f)| json!({ "name": n, "evidence": f }))
            .collect::<Vec<_>>());
        out["files"] = json!({ "total": names.len(), "assets": names.iter().filter(|n| n.starts_with("assets/")).count() });
    }
    let dexes = dex_files(b)?;
    let app_pkg = app_prefix_hint.map(str::to_string).or_else(|| {
        out["manifest"]["package"].as_str().map(|p| {
            format!("L{};", p.replace('.', "/"))
                .trim_end_matches(';')
                .to_string()
        })
    });
    let mut dex_info = Vec::new();
    let mut packages: BTreeMap<String, u64> = BTreeMap::new();
    let mut sensitive: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut native_methods = Vec::new();
    let mut load_libs: Vec<String> = Vec::new();
    let mut urls: Vec<String> = Vec::new();
    let mut found_secrets = Vec::new();
    let mut root_hits = Vec::new();
    let (mut n_classes, mut n_methods, mut n_app_classes, mut incomplete) =
        (0usize, 0usize, 0usize, 0usize);
    for f in &dexes {
        let d = match Dex::parse(&f.bytes) {
            Ok(d) => d,
            Err(e) => {
                rep = rep.limit("dex_parse", format!("{}: {e}", f.name));
                continue;
            }
        };
        for w in &d.warnings {
            rep = rep.limit("dex_truncated", format!("{}: {w}", f.name));
        }
        dex_info.push(json!({ "name": f.name, "version": d.version, "size": f.bytes.len(), "strings": d.strings.len(), "types": d.types.len(), "methods": d.methods.len(), "classes": d.classes.len() }));
        // Cadenas notables del pool
        for k in 0..d.strings.len() as u32 {
            let s = d.string(k);
            if (s.starts_with("http://") || s.starts_with("https://") || s.starts_with("wss://"))
                && urls.len() < 2000
                && !urls.contains(&s)
            {
                urls.push(s.clone());
            }
            if let Some(kind) = secrets(&s) {
                found_secrets.push(json!({ "kind": kind, "value_preview": format!("{}…", s.chars().take(8).collect::<String>()), "dex": f.name, "confidence": "inferred" }));
            }
            if ROOT_STRINGS.contains(&s.as_str()) && !root_hits.contains(&s) {
                root_hits.push(s);
            }
        }
        for c in &d.classes {
            n_classes += 1;
            let cname = d.type_desc(c.class);
            let pkg = cname
                .trim_start_matches('L')
                .rsplit_once('/')
                .map(|(p, _)| p.replace('/', "."))
                .unwrap_or_default();
            let top: String = pkg.split('.').take(3).collect::<Vec<_>>().join(".");
            *packages.entry(top).or_default() += 1;
            let is_app = app_pkg
                .as_ref()
                .is_some_and(|p| cname.starts_with(p.as_str()));
            if is_app {
                n_app_classes += 1;
            }
            let (_, ms) = d.class_methods(c);
            for m in ms {
                n_methods += 1;
                let mref = d.method_ref(m.idx);
                if m.access & 0x100 != 0 && native_methods.len() < 5000 {
                    native_methods.push(json!({ "method": mref, "jni_symbol": jni_symbol(&mref) }));
                }
                let Some((_, _, _, _, code)) = d.code(m.code_off) else {
                    continue;
                };
                let (r, ok) = dex::refs(code);
                if !ok {
                    incomplete += 1;
                }
                for &t in &r.calls {
                    let callee = d.method_ref(t);
                    if let Some((p, cat, desc)) =
                        SENSITIVE.iter().find(|(p, _, _)| callee.starts_with(p))
                    {
                        let e = sensitive.entry(cat).or_default();
                        if e.len() < 200 {
                            e.push(json!({ "api": callee, "caller": mref, "description": desc, "rule": p, "in_app_code": is_app }));
                        }
                    }
                    if callee.starts_with("Ljava/lang/System;->loadLibrary") {
                        // argumento: última const-string antes de la llamada (heurística)
                        if let Some(&s) = r.strings.last() {
                            let lib = d.string(s);
                            if !load_libs.contains(&lib) {
                                load_libs.push(lib);
                            }
                        }
                    }
                }
            }
        }
    }
    if incomplete > 0 {
        rep = rep.limit(
            "partial_bytecode",
            format!("{incomplete} métodos con bytecode no recorrido por completo"),
        );
    }
    if dexes.is_empty() {
        rep = rep.limit(
            "no_dex",
            "el APK no contiene classes*.dex (¿AAB, split APK o app solo nativa?)",
        );
    }
    let mut top_pk: Vec<(String, u64)> = packages.into_iter().collect();
    top_pk.sort_by_key(|x| std::cmp::Reverse(x.1));
    top_pk.truncate(40);
    let libs_present: Vec<String> = out["native_libraries"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    x["path"]
                        .as_str()
                        .map(|p| p.rsplit('/').next().unwrap_or("").to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let load_info: Vec<Value> = load_libs.iter().map(|l| json!({ "name": l, "file": format!("lib{l}.so"), "present": libs_present.iter().any(|p| *p == format!("lib{l}.so")) })).collect();
    let pkg = out["manifest"]["package"]
        .as_str()
        .unwrap_or("?")
        .to_string();
    let jadx = jadx::status();
    if !jadx["available"].as_bool().unwrap_or(false) {
        rep = rep.limit("provider_missing", "JADX no está instalado: no se genera Java descompilado (instala jadx y ponlo en el PATH o en REVA_JADX)");
    }
    for (cat, v) in &sensitive {
        if let Some(first) = v.first() {
            rep = rep.loc(
                Location::file(first["caller"].as_str().unwrap_or("").to_string())
                    .fact(format!("{cat}: {}", first["api"].as_str().unwrap_or(""))),
            );
        }
    }
    let cats: Vec<&str> = sensitive.keys().copied().collect();
    rep.summary = format!("{pkg}: {} DEX, {n_classes} clases ({n_app_classes} de la app), {n_methods} métodos, APIs sensibles: {}", dexes.len(), if cats.is_empty() { "—".into() } else { cats.join(", ") });
    out["dex"] = json!(dex_info);
    out["counts"] =
        json!({ "classes": n_classes, "app_classes": n_app_classes, "methods": n_methods });
    out["top_packages"] = json!(top_pk
        .into_iter()
        .map(|(p, n)| json!({ "package": p, "classes": n }))
        .collect::<Vec<_>>());
    out["sensitive_apis"] = json!(sensitive);
    out["jni"] = json!({ "native_methods": native_methods, "load_library": load_info });
    out["urls"] = json!(urls);
    out["secrets"] = json!(found_secrets);
    out["root_detection_strings"] = json!(root_hits);
    out["jadx"] = jadx;
    rep.data = out;
    rep.coverage = if incomplete == 0 {
        Coverage::complete(n_methods as u64)
    } else {
        Coverage::unknown("métodos con bytecode no recorrido completo")
    };
    Ok(rep)
}

/// Símbolo JNI estático esperado para un método native.
pub fn jni_symbol(mref: &str) -> String {
    let (cls, rest) = mref.split_once("->").unwrap_or((mref, ""));
    let name = rest.split('(').next().unwrap_or("");
    let esc = |s: &str| {
        s.replace('_', "_1")
            .replace(';', "_2")
            .replace('[', "_3")
            .replace('$', "_00024")
    };
    format!(
        "Java_{}_{}",
        esc(cls.trim_start_matches('L').trim_end_matches(';')).replace('/', "_"),
        esc(name)
    )
}

pub fn sniff(i: &Input) -> bool {
    dex::is_dex(&i.bytes)
        || (is_zip(&i.bytes) && reva_artifacts::util::find(&i.bytes, b"classes.dex").is_some())
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    analyze(i, None)
}

pub fn kinds() -> Vec<Kind> {
    vec![Kind {
        id: "android_apk",
        title: "Android APK/DEX (classes, methods, sensitive APIs)",
        inspect,
        sniff,
    }]
}
