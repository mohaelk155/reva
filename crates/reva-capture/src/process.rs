//! Capturas de proceso: plan de captura acotada y lectura de strace /
//! Process Monitor (CSV).

use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Plan de captura acotada (no ejecuta nada: devuelve comandos).
pub fn plan(target: &str, platform: &str, seconds: u32, focus: &[&str]) -> Value {
    let secs = seconds.clamp(5, 3600);
    let f = |k: &str| focus.is_empty() || focus.contains(&k);
    let mut steps = Vec::new();
    match platform {
        "windows" => {
            steps.push(json!({ "tool": "Process Monitor", "command": format!("Procmon64.exe /AcceptEula /Quiet /Minimized /BackingFile capture.pml /Runtime {secs}"), "then": "Procmon64.exe /OpenLog capture.pml /SaveAs capture.csv", "filter": format!("Process Name is {target}") }));
            if f("network") {
                steps.push(json!({ "tool": "pktmon/Wireshark", "command": format!("pktmon start --capture --file-name capture.etl & timeout /t {secs} & pktmon stop & pktmon etl2pcap capture.etl -o capture.pcapng") }));
            }
        }
        "macos" => {
            steps.push(json!({ "tool": "fs_usage", "command": format!("sudo fs_usage -w -f filesys,network {target} > fs_usage.txt & sleep {secs}; sudo kill $!") }));
            if f("network") {
                steps.push(json!({ "tool": "tcpdump", "command": format!("sudo tcpdump -i any -w capture.pcap & sleep {secs}; sudo kill $!") }));
            }
        }
        "android" => {
            steps.push(json!({ "tool": "frida-trace", "command": format!("frida-trace -U -f {target} -j '*!*certificate*' -i 'open*' -i 'connect' --runtime=v8 -o frida.log") }));
            steps.push(json!({ "tool": "tcpdump (root)", "command": format!("adb shell 'timeout {secs} tcpdump -i any -w /sdcard/capture.pcap' && adb pull /sdcard/capture.pcap") }));
        }
        _ => {
            let mut sets = Vec::new();
            if f("files") {
                sets.push("file");
            }
            if f("network") {
                sets.push("network");
            }
            if f("process") {
                sets.push("process");
            }
            let set = if sets.is_empty() {
                "all".to_string()
            } else {
                sets.join(",")
            };
            steps.push(json!({ "tool": "strace", "command": format!("timeout {secs} strace -f -tt -s 256 -e trace={set} -o strace.txt -- {target}") }));
            if f("network") {
                steps.push(json!({ "tool": "tcpdump", "command": format!("sudo timeout {secs} tcpdump -i any -w capture.pcap") }));
            }
        }
    }
    json!({
        "target": target, "platform": platform, "duration_s": secs, "focus": focus,
        "bounds": { "max_duration_s": secs, "max_output_mb": 512, "scope": "solo el proceso objetivo y sus hijos" },
        "safety": ["ejecutar en una VM o dispositivo de pruebas", "sin credenciales reales", "revisar los comandos antes de lanzarlos"],
        "steps": steps,
        "ingest": "pasa los ficheros resultantes a reva_inspect_network_capture / reva_inspect_pcap o reva capture <fichero>",
        "executed": false,
    })
}

/// strace -f -tt: syscalls, ficheros, conexiones, procesos.
pub fn parse_strace(text: &str) -> Value {
    static RX: std::sync::OnceLock<Option<(Regex, Regex, Regex)>> = std::sync::OnceLock::new();
    let Some((re, path_re, inet)) = RX
        .get_or_init(|| {
            Some((
                Regex::new(r#"^(?:\[pid\s+)?(\d+)?\]?\s*(?:(\d\d:\d\d:\d\d\.\d+)\s+)?(\w+)\((.*)\)\s+=\s+(-?\d+|\?|0x[0-9a-f]+)(?:\s+(\w+))?"#).ok()?,
                Regex::new(r#""([^"]{1,1024})""#).ok()?,
                Regex::new(r#"sin6?_port=htons\((\d+)\).*?(?:inet_addr\("([^"]+)"\)|inet_pton\(AF_INET6, "([^"]+)")"#).ok()?,
            ))
        })
        .as_ref()
    else {
        return Value::Null;
    };
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut files: BTreeMap<String, (u64, Vec<String>)> = BTreeMap::new();
    let mut conns: BTreeMap<String, u64> = BTreeMap::new();
    let mut execs = Vec::new();
    let mut failed: BTreeMap<String, u64> = BTreeMap::new();
    let mut pids = std::collections::BTreeSet::new();
    let mut lines = 0usize;
    for line in text.lines() {
        lines += 1;
        let Some(c) = re.captures(line) else { continue };
        let sys = c.get(3).map_or("", |m| m.as_str()).to_string();
        let args = c.get(4).map_or("", |m| m.as_str());
        let ret = c.get(5).map_or("", |m| m.as_str());
        if let Some(p) = c.get(1) {
            pids.insert(p.as_str().to_string());
        }
        *counts.entry(sys.clone()).or_default() += 1;
        if ret.starts_with('-') {
            if let Some(e) = c.get(6) {
                *failed.entry(format!("{sys} {}", e.as_str())).or_default() += 1;
            }
        }
        match sys.as_str() {
            "open" | "openat" | "creat" | "stat" | "lstat" | "newfstatat" | "access"
            | "faccessat" | "unlink" | "unlinkat" | "rename" | "mkdir" | "readlink" => {
                if let Some(p) = path_re.captures(args).and_then(|x| x.get(1)) {
                    let e = files.entry(p.as_str().to_string()).or_insert((0, vec![]));
                    e.0 += 1;
                    let op = if sys.starts_with("open") && args.contains("O_WRONLY")
                        || args.contains("O_RDWR")
                        || args.contains("O_CREAT")
                    {
                        "write"
                    } else if sys.starts_with("unlink") {
                        "delete"
                    } else {
                        "read"
                    };
                    let tag = if ret.starts_with('-') {
                        format!("{op}:fail")
                    } else {
                        op.to_string()
                    };
                    if !e.1.contains(&tag) {
                        e.1.push(tag);
                    }
                }
            }
            "connect" | "sendto" | "bind" => {
                if let Some(x) = inet.captures(args) {
                    let ip = x.get(2).or(x.get(3)).map_or("", |m| m.as_str());
                    let port = x.get(1).map_or("", |m| m.as_str());
                    *conns.entry(format!("{sys} {ip}:{port}")).or_default() += 1;
                } else if args.contains("AF_UNIX") {
                    if let Some(p) = path_re.captures(args).and_then(|x| x.get(1)) {
                        *conns
                            .entry(format!("{sys} unix:{}", p.as_str()))
                            .or_default() += 1;
                    }
                }
            }
            "execve" | "execveat" => {
                if let Some(p) = path_re.captures(args).and_then(|x| x.get(1)) {
                    execs.push(json!({ "path": p.as_str(), "result": ret }));
                }
            }
            _ => {}
        }
    }
    let mut top: Vec<(String, u64)> = counts.into_iter().collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    json!({
        "lines": lines, "processes": pids.len().max(1), "syscalls": top.into_iter().take(60).map(|(s, n)| json!({ "syscall": s, "count": n })).collect::<Vec<_>>(),
        "files": files.into_iter().take(5000).map(|(p, (n, ops))| json!({ "path": p, "count": n, "ops": ops })).collect::<Vec<_>>(),
        "network": conns.into_iter().map(|(k, n)| json!({ "endpoint": k, "count": n })).collect::<Vec<_>>(), "exec": execs,
        "errors": failed.into_iter().map(|(k, n)| json!({ "error": k, "count": n })).collect::<Vec<_>>(),
    })
}

/// Process Monitor exportado a CSV.
pub fn parse_procmon_csv(text: &str) -> Value {
    let mut lines = text.lines();
    let Some(head) = lines.next() else {
        return Value::Null;
    };
    let split = |l: &str| -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut q = false;
        for ch in l.chars() {
            match ch {
                '"' => q = !q,
                ',' if !q => out.push(std::mem::take(&mut cur)),
                _ => cur.push(ch),
            }
        }
        out.push(cur);
        out
    };
    let h = split(head.trim_start_matches('\u{feff}'));
    let col = |n: &str| h.iter().position(|x| x == n);
    let (Some(op), Some(path)) = (col("Operation"), col("Path")) else {
        return json!({ "error": "CSV sin columnas Operation/Path" });
    };
    let res = col("Result");
    let pname = col("Process Name");
    let mut ops: BTreeMap<String, u64> = BTreeMap::new();
    let mut reg: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut net = BTreeMap::new();
    let mut procs: BTreeMap<String, u64> = BTreeMap::new();
    let mut created = Vec::new();
    let mut n = 0usize;
    for l in lines {
        let r = split(l);
        let (Some(o), Some(p)) = (r.get(op), r.get(path)) else {
            continue;
        };
        n += 1;
        *ops.entry(o.clone()).or_default() += 1;
        if let Some(pn) = pname.and_then(|i| r.get(i)) {
            *procs.entry(pn.clone()).or_default() += 1;
        }
        let result = res.and_then(|i| r.get(i)).cloned().unwrap_or_default();
        if o.starts_with("Reg") {
            let e = reg.entry(p.clone()).or_default();
            let t = format!("{o}:{result}");
            if !e.contains(&t) && e.len() < 8 {
                e.push(t);
            }
        } else if o.starts_with("TCP") || o.starts_with("UDP") {
            *net.entry(format!("{o} {p}")).or_insert(0u64) += 1;
        } else if o == "Process Create" {
            created.push(p.clone());
        } else if o.contains("File")
            || o == "ReadFile"
            || o == "WriteFile"
            || o == "SetDispositionInformationFile"
        {
            let e = files.entry(p.clone()).or_default();
            if !e.contains(o) && e.len() < 8 {
                e.push(o.clone());
            }
        }
    }
    let persistence: Vec<&String> = reg
        .keys()
        .filter(|k| {
            let l = k.to_ascii_lowercase();
            l.contains("\\currentversion\\run")
                || l.contains("\\services\\")
                || l.contains("winlogon")
                || l.contains("image file execution options")
        })
        .collect();
    json!({
        "events": n, "operations": ops, "processes": procs, "process_create": created,
        "registry": reg.iter().take(5000).map(|(k, v)| json!({ "key": k, "ops": v })).collect::<Vec<_>>(), "persistence_keys": persistence,
        "files": files.iter().take(5000).map(|(k, v)| json!({ "path": k, "ops": v })).collect::<Vec<_>>(),
        "network": net.into_iter().map(|(k, v)| json!({ "event": k, "count": v })).collect::<Vec<_>>(),
    })
}
