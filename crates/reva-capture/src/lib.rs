//! Capturas y entornos: HAR/SAZ, pcap/pcapng (+TShark opcional), sigrok,
//! plists/bundles de Apple, capturas de proceso (strace/Procmon y plan),
//! webs guardadas e instalaciones de escritorio.
// `Value[..]` de serde_json no entra en pánico; los índices de bytes de red
// se comprueban con `get` antes de usarse y la robustez se prueba en tests.
#![allow(clippy::indexing_slicing, clippy::type_complexity)]

pub mod apple;
pub mod http;
pub mod ios;
pub mod pcap;
pub mod process;
pub mod site;
pub mod tools;

use reva_artifacts::util::{is_zip, read_zip};
use reva_artifacts::{Input, Kind, Report};
use reva_core::evidence::{Coverage, Location};
use serde_json::{json, Value};

fn http_report(kind: &str, ex: &[http::Exchange], meta: Value) -> Report {
    let v = http::summarize(ex, meta);
    let mut rep = Report::new(kind, "", Value::Null);
    let hosts = v["hosts"].as_object().map_or(0, |h| h.len());
    let eps = v["endpoints"].as_array().map_or(0, Vec::len);
    if !v["credentials_seen"].as_array().is_none_or(Vec::is_empty) {
        rep = rep.limit(
            "redacted",
            "las cabeceras de credenciales se muestran truncadas",
        );
    }
    for e in v["endpoints"].as_array().into_iter().flatten().take(200) {
        rep = rep.loc(
            Location::file(format!(
                "{}{}",
                e["host"].as_str().unwrap_or(""),
                e["path_template"].as_str().unwrap_or("")
            ))
            .fact(format!(
                "{} ×{}",
                e["method"].as_str().unwrap_or(""),
                e["count"]
            )),
        );
    }
    rep.summary = format!(
        "{} peticiones, {hosts} hosts, {eps} endpoints, {} en HTTP en claro",
        ex.len(),
        v["cleartext_http"].as_array().map_or(0, Vec::len)
    );
    rep.coverage = Coverage::complete(ex.len() as u64);
    rep.data = v;
    rep
}

pub fn sniff_har(i: &Input) -> bool {
    let h = &i.bytes[..i.bytes.len().min(2048)];
    i.ext() == "har"
        || (h.trim_ascii_start().starts_with(b"{")
            && reva_artifacts::util::find(h, b"\"log\"").is_some()
            && reva_artifacts::util::find(h, b"\"entries\"").is_some())
}
pub fn inspect_har(i: &Input) -> Result<Report, String> {
    let (ex, meta) = http::parse_har(&i.bytes)?;
    Ok(http_report("har", &ex, meta))
}

pub fn sniff_mitm(i: &Input) -> bool {
    http::is_mitm(&i.bytes)
}
pub fn inspect_mitm(i: &Input) -> Result<Report, String> {
    let (ex, meta) = http::parse_mitm(&i.bytes)?;
    Ok(http_report("mitmproxy", &ex, meta))
}

pub fn sniff_saz(i: &Input) -> bool {
    is_zip(&i.bytes)
        && (i.ext() == "saz"
            || reva_artifacts::util::find(&i.bytes, b"raw/").is_some()
                && reva_artifacts::util::find(&i.bytes, b"_c.txt").is_some())
}
pub fn inspect_saz(i: &Input) -> Result<Report, String> {
    let (ex, meta) = http::parse_saz(&i.bytes)?;
    Ok(http_report("saz", &ex, meta))
}

pub fn sniff_pcap(i: &Input) -> bool {
    pcap::is_pcap(&i.bytes)
}
pub fn inspect_pcap(i: &Input) -> Result<Report, String> {
    let (v, warn) = pcap::summarize(&i.bytes, 2_000_000);
    let mut rep = Report::new("pcap", "", Value::Null);
    for w in warn {
        rep = rep.limit("pcap", w);
    }
    if v["truncated_at"].is_number() {
        rep = rep.limit(
            "truncated",
            "más de 2.000.000 paquetes: se resumen los primeros",
        );
    }
    let ts = tools::status(
        "tshark",
        "REVA_TSHARK",
        "instala Wireshark (incluye tshark) o define REVA_TSHARK",
    );
    rep = rep.limit("payload_not_reassembled", "sin reensamblado TCP: HTTP/SNI se leen del primer segmento; para disección completa usa TShark");
    for s in v["tls_sni"].as_array().into_iter().flatten() {
        rep = rep.loc(
            Location::file(s["server_name"].as_str().unwrap_or("").to_string())
                .fact("TLS ClientHello (SNI)"),
        );
    }
    rep.summary = format!(
        "{} {}: {} paquetes, {} conversaciones, {} consultas DNS, {} SNI, {} peticiones HTTP",
        v["format"].as_str().unwrap_or(""),
        i.name,
        v["packets"],
        v["conversation_total"],
        v["dns"].as_array().map_or(0, Vec::len),
        v["tls_sni"].as_array().map_or(0, Vec::len),
        v["http_requests"].as_array().map_or(0, Vec::len)
    );
    rep.coverage = if v["truncated_at"].is_number() {
        Coverage::unknown("captura truncada")
    } else {
        Coverage::complete(v["packets"].as_u64().unwrap_or(0))
    };
    rep.data = v;
    rep.data["tshark"] = ts;
    Ok(rep)
}

pub fn sniff_sigrok(i: &Input) -> bool {
    is_zip(&i.bytes)
        && (i.ext() == "sr"
            || reva_artifacts::util::find(&i.bytes, b"metadata").is_some()
                && reva_artifacts::util::find(&i.bytes, b"logic-1").is_some())
}
pub fn inspect_sigrok(i: &Input) -> Result<Report, String> {
    let files = read_zip(&i.bytes, &|n| n == "metadata" || n == "version", 1 << 20)?;
    let meta = files
        .iter()
        .find(|f| f.name == "metadata")
        .and_then(|f| f.data.as_ref())
        .ok_or("sigrok: falta metadata")?;
    let text = String::from_utf8_lossy(meta);
    let mut sections: serde_json::Map<String, Value> = serde_json::Map::new();
    let mut cur = String::from("global");
    for l in text.lines() {
        let l = l.trim();
        if let Some(s) = l.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            cur = s.to_string();
            sections.entry(cur.clone()).or_insert(json!({}));
        } else if let Some((k, v)) = l.split_once('=') {
            sections.entry(cur.clone()).or_insert(json!({}))[k.trim()] = json!(v.trim());
        }
    }
    let all = read_zip(&i.bytes, &|_| false, 0)?;
    let chunks: Vec<&reva_artifacts::util::ZipFile> = all
        .iter()
        .filter(|f| f.name.starts_with("logic-") || f.name.starts_with("analog-"))
        .collect();
    let bytes: u64 = chunks.iter().map(|f| f.size).sum();
    let dev = sections
        .iter()
        .find(|(k, _)| k.starts_with("device"))
        .map(|(_, v)| v.clone())
        .unwrap_or(Value::Null);
    let probes: Vec<Value> = dev
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| k.starts_with("probe"))
                .map(|(k, v)| json!({ "probe": k, "name": v }))
                .collect()
        })
        .unwrap_or_default();
    let unit = dev["unitsize"]
        .as_str()
        .and_then(|u| u.parse::<u64>().ok())
        .unwrap_or(1)
        .max(1);
    let samples = bytes / unit;
    let rate = dev["samplerate"].as_str().unwrap_or("?").to_string();
    let mut rep = Report::new("sigrok", "", Value::Null);
    let st = tools::status(
        "sigrok-cli",
        "REVA_SIGROK",
        "instala sigrok-cli para decodificar protocolos (i2c, spi, uart…)",
    );
    if st["available"] == false {
        rep = rep.limit(
            "provider_missing",
            "sigrok-cli no está instalado: se resume la captura pero no se decodifican protocolos",
        );
    }
    rep.summary = format!(
        "captura sigrok: {} canales, {samples} muestras a {rate}",
        probes.len()
    );
    rep.data = json!({ "metadata": sections, "probes": probes, "samplerate": rate, "chunks": chunks.len(), "bytes": bytes, "samples": samples, "sigrok_cli": st });
    Ok(rep)
}

pub fn sniff_plist(i: &Input) -> bool {
    apple::is_plist(&i.bytes)
}
pub fn inspect_plist(i: &Input) -> Result<Report, String> {
    let v = apple::plist_to_json(&i.bytes)?;
    let mut rep = Report::new("plist", "", Value::Null);
    let is_info = v.get("CFBundleIdentifier").is_some();
    let summary = if is_info {
        apple::info_summary(&v)
    } else {
        Value::Null
    };
    if is_info {
        for issue in summary["ats_issues"].as_array().into_iter().flatten() {
            rep = rep
                .loc(Location::file(i.name.clone()).fact(issue.as_str().unwrap_or("").to_string()));
        }
    }
    rep.summary = if is_info {
        format!(
            "Info.plist {} {} ({} permisos, {} esquemas URL)",
            summary["bundle_id"].as_str().unwrap_or("?"),
            summary["version"].as_str().unwrap_or(""),
            summary["permissions"].as_object().map_or(0, |o| o.len()),
            summary["url_schemes"].as_array().map_or(0, Vec::len)
        )
    } else {
        format!(
            "plist {} con {} claves",
            if i.bytes.starts_with(b"bplist") {
                "binario"
            } else {
                "XML"
            },
            v.as_object().map_or(0, |o| o.len())
        )
    };
    rep.data = json!({ "format": if i.bytes.starts_with(b"bplist") { "binary" } else { "xml" }, "summary": summary, "plist": v });
    Ok(rep)
}

pub fn sniff_provision(i: &Input) -> bool {
    matches!(i.ext().as_str(), "mobileprovision" | "provisionprofile")
        || (i.bytes.first() == Some(&0x30)
            && reva_artifacts::util::find(&i.bytes[..i.bytes.len().min(8192)], b"<plist").is_some())
}
pub fn inspect_provision(i: &Input) -> Result<Report, String> {
    let p = apple::embedded_plist(&i.bytes).ok_or("no se encontró el plist dentro del perfil")?;
    let s = apple::provision_summary(&p);
    let sd = reva_artifacts::der::signed_data(&i.bytes);
    let mut rep = Report::new("mobileprovision", "", Value::Null);
    rep.summary = format!(
        "perfil {} ({}) de {} — caduca {}",
        s["name"].as_str().unwrap_or("?"),
        s["type"].as_str().unwrap_or("?"),
        s["team"].as_str().unwrap_or("?"),
        s["expiration"].as_str().unwrap_or("?")
    );
    rep.data = json!({ "summary": s, "signature": sd, "profile": p });
    Ok(rep.limit("not_verified", "la firma CMS del perfil no se verifica"))
}

pub fn sniff_strace(i: &Input) -> bool {
    let h = String::from_utf8_lossy(&i.bytes[..i.bytes.len().min(4096)]);
    h.lines()
        .take(20)
        .filter(|l| {
            l.contains("execve(")
                || l.contains("openat(")
                || l.contains("mmap(")
                || l.contains(") = ")
        })
        .count()
        >= 3
}
pub fn inspect_strace(i: &Input) -> Result<Report, String> {
    let v = process::parse_strace(&String::from_utf8_lossy(&i.bytes));
    let mut rep = Report::new("strace", "", Value::Null);
    rep.summary = format!(
        "strace: {} líneas, {} ficheros, {} endpoints de red, {} exec",
        v["lines"],
        v["files"].as_array().map_or(0, Vec::len),
        v["network"].as_array().map_or(0, Vec::len),
        v["exec"].as_array().map_or(0, Vec::len)
    );
    rep.data = v;
    Ok(rep)
}

pub fn sniff_procmon(i: &Input) -> bool {
    let h = String::from_utf8_lossy(&i.bytes[..i.bytes.len().min(1024)]);
    let first = h.lines().next().unwrap_or("");
    first.contains("\"Operation\"") && first.contains("\"Path\"")
        || (first.contains("Operation") && first.contains("Process Name") && i.ext() == "csv")
}
pub fn inspect_procmon(i: &Input) -> Result<Report, String> {
    let v = process::parse_procmon_csv(&String::from_utf8_lossy(&i.bytes));
    if v.get("error").is_some() {
        return Err(v["error"].as_str().unwrap_or("CSV inválido").to_string());
    }
    let mut rep = Report::new("procmon", "", Value::Null);
    for k in v["persistence_keys"].as_array().into_iter().flatten() {
        rep = rep.loc(
            Location::file(k.as_str().unwrap_or("").to_string())
                .fact("clave de persistencia tocada"),
        );
    }
    rep.summary = format!(
        "Process Monitor: {} eventos, {} claves de registro, {} ficheros, {} de persistencia",
        v["events"],
        v["registry"].as_array().map_or(0, Vec::len),
        v["files"].as_array().map_or(0, Vec::len),
        v["persistence_keys"].as_array().map_or(0, Vec::len)
    );
    rep.data = v;
    Ok(rep)
}

pub fn kinds() -> Vec<Kind> {
    vec![
        Kind {
            id: "pcap",
            title: "pcap/pcapng network capture",
            inspect: inspect_pcap,
            sniff: sniff_pcap,
        },
        Kind {
            id: "har",
            title: "HAR (HTTP Archive)",
            inspect: inspect_har,
            sniff: sniff_har,
        },
        Kind {
            id: "ipa",
            title: "iOS app (.ipa)",
            inspect: ios::inspect_ipa,
            sniff: ios::sniff_ipa,
        },
        Kind {
            id: "deb_package",
            title: "Debian/jailbreak package (.deb, Theos tweaks)",
            inspect: ios::inspect_deb,
            sniff: ios::sniff_deb,
        },
        Kind {
            id: "mitmproxy",
            title: "mitmproxy flows (mitmdump -w)",
            inspect: inspect_mitm,
            sniff: sniff_mitm,
        },
        Kind {
            id: "saz",
            title: "Fiddler SAZ",
            inspect: inspect_saz,
            sniff: sniff_saz,
        },
        Kind {
            id: "sigrok",
            title: "sigrok logic capture (.sr)",
            inspect: inspect_sigrok,
            sniff: sniff_sigrok,
        },
        Kind {
            id: "mobileprovision",
            title: "Apple provisioning profile",
            inspect: inspect_provision,
            sniff: sniff_provision,
        },
        Kind {
            id: "plist",
            title: "Apple property list",
            inspect: inspect_plist,
            sniff: sniff_plist,
        },
        Kind {
            id: "procmon",
            title: "Process Monitor CSV",
            inspect: inspect_procmon,
            sniff: sniff_procmon,
        },
        Kind {
            id: "strace",
            title: "strace log",
            inspect: inspect_strace,
            sniff: sniff_strace,
        },
    ]
}
