//! Análisis en vivo de Reva: procesos (PTY, interacciones, ficheros,
//! syscalls y comparación de ejecuciones), navegador (CDP), dispositivos
//! Android (adb) y Frida. Todo está acotado en tiempo y tamaño; nada se
//! ejecuta sin que el llamante lo pida explícitamente.
#![allow(clippy::indexing_slicing)] // índices sobre slices ya acotados

pub mod adb;
pub mod browser;
pub mod frida;
pub mod fsobs;
pub mod process;

use serde_json::{json, Value};

/// Estado de las capacidades en vivo (para doctor/capabilities).
pub fn status() -> Value {
    json!({
        "process_capture": { "available": true, "pty": true, "syscalls": cfg!(target_os = "linux") && which("strace") },
        "browser": match browser::find_chrome() { Some(p) => json!({ "available": true, "path": p.to_string_lossy() }), None => json!({ "available": false, "remediation": { "action": "install_chrome", "hint": "instala Chrome, Chromium, Edge o Brave, o define REVA_CHROME" } }) },
        "adb": match adb::find_adb() { Some(p) => json!({ "available": true, "path": p.to_string_lossy() }), None => json!({ "available": false, "remediation": { "action": "install_adb", "hint": "instala Android platform-tools o define REVA_ADB" } }) },
        "frida": match frida::frida_version() { Some(v) => json!({ "available": true, "version": v }), None => json!({ "available": false, "remediation": { "action": "install_frida", "hint": "pip install frida-tools" } }) },
    })
}

fn which(n: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(n).is_file()))
}
