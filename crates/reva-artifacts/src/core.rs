//! Crashes de Linux grabados: volcados de memoria ELF (ET_CORE, de
//! systemd-coredump, `ulimit -c` o gcore) e informes de apport (.crash).
//! Señal, dirección del fallo, hilos con registros, ficheros mapeados,
//! módulo que falla y una pila inferida por escaneo (marcada como tal).

use crate::util::{cstr_at, Rd};
use crate::{Input, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

const NT_PRSTATUS: u32 = 1;
const NT_PRPSINFO: u32 = 3;
const NT_AUXV: u32 = 6;
const NT_FILE: u32 = 0x4649_4c45;
const NT_SIGINFO: u32 = 0x5349_4749;

pub fn sniff_core(i: &Input) -> bool {
    let b = &i.bytes;
    b.starts_with(b"\x7fELF") && b.len() > 0x12 && u16::from_le_bytes([b[0x10], b[0x11]]) == 4
}

pub fn sniff_apport(i: &Input) -> bool {
    let head = String::from_utf8_lossy(&i.bytes[..i.bytes.len().min(4096)]);
    (i.ext() == "crash" || head.starts_with("ProblemType:")) && head.contains("ProblemType:")
}

fn signame(n: u64) -> &'static str {
    match n {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        31 => "SIGSYS",
        _ => "?",
    }
}

const X64_REGS: &[&str] = &[
    "r15", "r14", "r13", "r12", "rbp", "rbx", "r11", "r10", "r9", "r8", "rax", "rcx", "rdx", "rsi", "rdi",
    "orig_rax", "rip", "cs", "eflags", "rsp", "ss", "fs_base", "gs_base", "ds", "es", "fs", "gs",
];

struct Map {
    start: u64,
    end: u64,
    file_ofs: u64,
    path: String,
}

struct Seg {
    vaddr: u64,
    filesz: u64,
    offset: u64,
    flags: u32,
}

fn read_mem<'a>(b: &'a [u8], segs: &[Seg], addr: u64, len: usize) -> Option<&'a [u8]> {
    let s = segs.iter().find(|s| addr >= s.vaddr && addr + len as u64 <= s.vaddr + s.filesz)?;
    let o = (s.offset + addr - s.vaddr) as usize;
    b.get(o..o + len)
}

pub fn inspect_core(i: &Input) -> Result<Report, String> {
    let b = &i.bytes;
    if !sniff_core(i) {
        return Err("no es un volcado ELF (ET_CORE)".into());
    }
    let is64 = b.get(4) == Some(&2);
    let le = b.get(5) == Some(&1);
    if !le {
        return Err("volcados big-endian no soportados".into());
    }
    let machine = u16::from_le_bytes([b[0x12], b[0x13]]);
    let arch = match machine {
        62 => "x86_64",
        183 => "aarch64",
        3 => "x86",
        40 => "arm",
        _ => "desconocida",
    };
    let mut r = Rd::at(b, if is64 { 0x20 } else { 0x1c });
    let (phoff, phentsize, phnum) = if is64 {
        let ph = r.u64le().unwrap_or(0) as usize;
        let mut r2 = Rd::at(b, 0x36);
        let es = r2.u16le().unwrap_or(0) as usize;
        let n = r2.u16le().unwrap_or(0) as usize;
        (ph, es, n)
    } else {
        let ph = r.u32le().unwrap_or(0) as usize;
        let mut r2 = Rd::at(b, 0x2a);
        let es = r2.u16le().unwrap_or(0) as usize;
        let n = r2.u16le().unwrap_or(0) as usize;
        (ph, es, n)
    };
    let mut segs = Vec::new();
    let mut notes: Vec<(u32, &[u8])> = Vec::new();
    for k in 0..phnum.min(65_535) {
        let mut p = Rd::at(b, phoff + k * phentsize);
        let typ = p.u32le().unwrap_or(0);
        let (flags, offset, vaddr, filesz) = if is64 {
            let f = p.u32le().unwrap_or(0);
            let o = p.u64le().unwrap_or(0);
            let v = p.u64le().unwrap_or(0);
            let _pa = p.u64le();
            let fs = p.u64le().unwrap_or(0);
            (f, o, v, fs)
        } else {
            let o = u64::from(p.u32le().unwrap_or(0));
            let v = u64::from(p.u32le().unwrap_or(0));
            let _pa = p.u32le();
            let fs = u64::from(p.u32le().unwrap_or(0));
            let _ms = p.u32le();
            let f = p.u32le().unwrap_or(0);
            (f, o, v, fs)
        };
        if typ == 1 {
            segs.push(Seg { vaddr, filesz, offset, flags });
        } else if typ == 4 {
            let Some(nb) = b.get(offset as usize..(offset + filesz) as usize) else { continue };
            let mut n = Rd::new(nb);
            while n.left() >= 12 {
                let (Some(namesz), Some(descsz), Some(t)) = (n.u32le(), n.u32le(), n.u32le()) else { break };
                let al = |x: u32| (x as usize).div_ceil(4) * 4;
                if n.skip(al(namesz)).is_none() {
                    break;
                }
                let Some(desc) = n.bytes(descsz as usize) else { break };
                let _ = n.skip(al(descsz) - descsz as usize);
                notes.push((t, desc));
            }
        }
    }
    let mut maps: Vec<Map> = Vec::new();
    let mut threads = Vec::new();
    let mut process = json!({});
    let mut siginfo = json!(null);
    let mut auxv = 0usize;
    for (t, d) in &notes {
        match *t {
            NT_FILE if is64 => {
                let mut r = Rd::new(d);
                let count = r.u64le().unwrap_or(0) as usize;
                let page = r.u64le().unwrap_or(4096);
                let mut ents = Vec::new();
                for _ in 0..count.min(100_000) {
                    let (Some(s), Some(e), Some(o)) = (r.u64le(), r.u64le(), r.u64le()) else { break };
                    ents.push((s, e, o * page));
                }
                for (s, e, o) in ents {
                    let path = r.cstr(4096).unwrap_or_default();
                    maps.push(Map { start: s, end: e, file_ofs: o, path });
                }
            }
            NT_PRSTATUS => {
                let mut r = Rd::new(d);
                let signo = r.u32le().unwrap_or(0);
                let _code = r.u32le();
                let _errno = r.u32le();
                let cursig = r.u16le().unwrap_or(0);
                let tid = if is64 { Rd::at(d, 32).u32le() } else { Rd::at(d, 24).u32le() };
                let mut regs = serde_json::Map::new();
                let (pc, sp) = match (arch, is64) {
                    ("x86_64", true) => {
                        let mut rr = Rd::at(d, 112);
                        for name in X64_REGS {
                            if let Some(v) = rr.u64le() {
                                regs.insert((*name).into(), json!(format!("{v:#x}")));
                            }
                        }
                        let g = |n: &str| regs.get(n).and_then(|v| v.as_str()).and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok());
                        (g("rip"), g("rsp"))
                    }
                    ("aarch64", true) => {
                        let mut rr = Rd::at(d, 112);
                        let mut vals = Vec::new();
                        for k in 0..34 {
                            if let Some(v) = rr.u64le() {
                                let name = match k {
                                    31 => "sp".to_string(),
                                    32 => "pc".to_string(),
                                    33 => "pstate".to_string(),
                                    29 => "fp".to_string(),
                                    30 => "lr".to_string(),
                                    _ => format!("x{k}"),
                                };
                                regs.insert(name, json!(format!("{v:#x}")));
                                vals.push(v);
                            }
                        }
                        (vals.get(32).copied(), vals.get(31).copied())
                    }
                    _ => (None, None),
                };
                threads.push(json!({ "tid": tid, "signal": signo, "current_signal": cursig, "pc": pc.map(|x| format!("{x:#x}")), "sp": sp.map(|x| format!("{x:#x}")), "registers": regs, "_pc": pc, "_sp": sp }));
            }
            NT_PRPSINFO => {
                let (fo, ao) = if is64 { (40, 56) } else { (28, 44) };
                let state = d.first().copied().unwrap_or(0);
                let uid = if is64 { Rd::at(d, 16).u32le() } else { Rd::at(d, 12).u16le().map(u32::from) };
                let pid = if is64 { Rd::at(d, 24).u32le() } else { Rd::at(d, 16).u32le() };
                process = json!({ "command": cstr_at(d, fo, 16), "args": cstr_at(d, ao, 80), "uid": uid, "pid": pid, "state": state });
            }
            NT_SIGINFO => {
                let mut r = Rd::new(d);
                let signo = r.u32le().unwrap_or(0);
                let errno = r.u32le().unwrap_or(0);
                let code = r.i32le().unwrap_or(0);
                let addr = if is64 { Rd::at(d, 16).u64le() } else { Rd::at(d, 12).u32le().map(u64::from) };
                let fault = matches!(signo, 4 | 7 | 8 | 11).then_some(addr).flatten();
                siginfo = json!({ "signal": signo, "name": signame(u64::from(signo)), "code": code, "errno": errno, "fault_address": fault.map(|a| format!("{a:#x}")) });
            }
            NT_AUXV => auxv = d.len() / if is64 { 16 } else { 8 },
            _ => {}
        }
    }
    let module_of = |a: u64| -> Option<Value> {
        maps.iter().find(|m| a >= m.start && a < m.end).map(|m| {
            let name = m.path.rsplit('/').next().unwrap_or(&m.path);
            json!({ "module": name, "path": m.path, "offset": format!("{:#x}", a - m.start + m.file_ofs), "symbolic": format!("{name}+{:#x}", a - m.start + m.file_ofs) })
        })
    };
    let exec_ranges: Vec<&Map> = maps
        .iter()
        .filter(|m| segs.iter().any(|s| s.vaddr == m.start && s.flags & 1 != 0) || m.path.ends_with(".so") || m.path.contains(".so."))
        .collect();
    let mut out_threads = Vec::new();
    for (k, t) in threads.iter().enumerate() {
        let mut t = t.clone();
        if let Some(pc) = t["_pc"].as_u64() {
            t["pc_module"] = module_of(pc).unwrap_or(Value::Null);
        }
        // pila inferida: palabras de la pila que apuntan a código mapeado
        if let (Some(sp), true) = (t["_sp"].as_u64(), is64) {
            let mut frames = Vec::new();
            for w in 0..2048u64 {
                let Some(bytes) = read_mem(b, &segs, sp + w * 8, 8) else { break };
                let v = u64::from_le_bytes(bytes.try_into().unwrap_or([0; 8]));
                if exec_ranges.iter().any(|m| v >= m.start && v < m.end) {
                    if let Some(m) = module_of(v) {
                        frames.push(json!({ "stack_slot": format!("{:#x}", sp + w * 8), "address": format!("{v:#x}"), "location": m["symbolic"] }));
                    }
                }
                if frames.len() >= 24 {
                    break;
                }
            }
            t["inferred_stack"] = json!(frames);
        }
        if let Some(o) = t.as_object_mut() {
            o.remove("_pc");
            o.remove("_sp");
        }
        t["index"] = json!(k);
        out_threads.push(t);
    }
    let crashing = out_threads.first().cloned();
    let sig = siginfo["signal"].as_u64().or_else(|| crashing.as_ref().and_then(|t| t["current_signal"].as_u64())).unwrap_or(0);
    let mut modules: Vec<String> = maps.iter().map(|m| m.path.clone()).collect();
    modules.dedup();
    let exe = maps.first().map(|m| m.path.clone());
    let mut rep = Report::new("linux_core", "", Value::Null);
    let pcmod = crashing.as_ref().and_then(|t| t["pc_module"]["symbolic"].as_str().map(str::to_string));
    rep.summary = format!(
        "volcado de Linux ({arch}): {} {} en {} — {} hilos, {} ficheros mapeados",
        process["command"].as_str().unwrap_or("?"),
        signame(sig),
        pcmod.clone().unwrap_or_else(|| "?".into()),
        out_threads.len(),
        modules.len()
    );
    if let Some(p) = &pcmod {
        rep = rep.loc(Location::at_offset(0).fact(format!("PC del hilo que falla: {p}")));
    }
    if maps.is_empty() {
        rep = rep.limit("no_file_note", "sin nota NT_FILE: no se pueden asociar direcciones a ficheros");
    }
    rep = rep.limit("inferred_stack", "la pila se infiere escaneando palabras de la pila que apuntan a código mapeado: puede contener marcos falsos; simboliza con los binarios originales (reva open) o gdb");
    if segs.iter().all(|s| s.filesz == 0) {
        rep = rep.limit("no_memory", "el volcado no incluye memoria (filtrado por coredump_filter)");
    }
    rep.data = json!({
        "arch": arch, "bits": if is64 { 64 } else { 32 }, "process": process, "signal": { "number": sig, "name": signame(sig) }, "siginfo": siginfo,
        "executable": exe, "crashing_thread": crashing, "threads": out_threads,
        "mappings": maps.iter().take(5000).map(|m| json!({ "start": format!("{:#x}", m.start), "end": format!("{:#x}", m.end), "file_offset": format!("{:#x}", m.file_ofs), "path": m.path })).collect::<Vec<_>>(),
        "modules": modules, "memory_segments": segs.len(), "memory_bytes": segs.iter().map(|s| s.filesz).sum::<u64>(), "auxv_entries": auxv,
    });
    rep.coverage = Coverage::complete(out_threads.len() as u64);
    Ok(rep)
}

/// Informe de apport (Ubuntu): pares clave/valor; CoreDump se omite.
pub fn inspect_apport(i: &Input) -> Result<Report, String> {
    let t = String::from_utf8_lossy(&i.bytes);
    let mut fields: Vec<(String, String)> = Vec::new();
    for l in t.lines() {
        if let Some(rest) = l.strip_prefix(' ') {
            if let Some(last) = fields.last_mut() {
                if last.1.len() < 64_000 {
                    last.1.push('\n');
                    last.1.push_str(rest);
                }
            }
        } else if let Some((k, v)) = l.split_once(':') {
            fields.push((k.to_string(), v.trim().to_string()));
        }
    }
    let get = |k: &str| fields.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let mut obj = serde_json::Map::new();
    let mut has_core = false;
    for (k, v) in &fields {
        if k == "CoreDump" {
            has_core = true;
            continue;
        }
        if k.starts_with("ProcMaps") || k == "ProcEnviron" && v.len() > 4000 {
            obj.insert(k.clone(), json!(format!("({} líneas)", v.lines().count())));
            continue;
        }
        obj.insert(k.clone(), json!(v.trim()));
    }
    let sig = get("Signal").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let mut rep = Report::new("apport_crash", format!(
        "informe apport: {} {} ({})",
        get("ExecutablePath").unwrap_or_else(|| "?".into()),
        if sig > 0 { signame(sig) } else { "" },
        get("ProblemType").unwrap_or_default()
    ), json!({
        "problem_type": get("ProblemType"), "executable": get("ExecutablePath"), "package": get("Package"), "signal": sig, "signal_name": signame(sig),
        "stacktrace_top": get("StacktraceTop").map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>()),
        "distro": get("DistroRelease"), "architecture": get("Architecture"), "date": get("Date"), "has_core_dump": has_core,
        "fields": obj,
    }));
    if has_core {
        rep = rep.limit("embedded_core", "el CoreDump embebido (base64+gzip) no se decodifica aquí: extráelo con `apport-unpack` y analiza el fichero CoreDump con Reva");
    }
    Ok(rep)
}
