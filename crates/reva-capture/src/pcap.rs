//! pcap / pcapng nativo: conversaciones, protocolos, DNS, SNI TLS, HTTP.

use reva_artifacts::util::Rd;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};

pub fn is_pcap(b: &[u8]) -> bool {
    matches!(
        b.get(..4),
        Some(
            [0xd4, 0xc3, 0xb2, 0xa1]
                | [0xa1, 0xb2, 0xc3, 0xd4]
                | [0x4d, 0x3c, 0xb2, 0xa1]
                | [0xa1, 0xb2, 0x3c, 0x4d]
                | [0x0a, 0x0d, 0x0d, 0x0a]
        )
    )
}

pub struct Packet<'a> {
    pub ts: f64,
    pub link: u32,
    pub data: &'a [u8],
}

fn u16x(b: &[u8], o: usize, le: bool) -> Option<u16> {
    let x = b.get(o..o + 2)?;
    Some(if le {
        u16::from_le_bytes([x[0], x[1]])
    } else {
        u16::from_be_bytes([x[0], x[1]])
    })
}
fn u32x(b: &[u8], o: usize, le: bool) -> Option<u32> {
    let x: [u8; 4] = b.get(o..o + 4)?.try_into().ok()?;
    Some(if le {
        u32::from_le_bytes(x)
    } else {
        u32::from_be_bytes(x)
    })
}

/// Paquetes (máx `max`). Devuelve (paquetes, formato, avisos).
pub fn packets(b: &[u8], max: usize) -> (Vec<Packet<'_>>, &'static str, Vec<String>) {
    let mut out = Vec::new();
    let mut warn = Vec::new();
    if b.starts_with(&[0x0a, 0x0d, 0x0d, 0x0a]) {
        let mut le = true;
        let mut links: Vec<(u32, f64)> = Vec::new(); // (linktype, divisor ts)
        let mut p = 0usize;
        while p + 12 <= b.len() && out.len() < max {
            let Some(ty) = u32x(b, p, le) else { break };
            if ty == 0x0a0d_0d0a {
                le = b.get(p + 8..p + 12) == Some(&[0x4d, 0x3c, 0x2b, 0x1a]);
                links.clear();
            }
            let Some(len) = u32x(b, p + 4, le).map(|x| x as usize) else {
                break;
            };
            if len < 12 || p + len > b.len() {
                warn.push(format!("bloque truncado en {p:#x}"));
                break;
            }
            let body = &b[p + 8..p + len - 4];
            match ty {
                1 => {
                    let lt = u32::from(u16x(body, 0, le).unwrap_or(1));
                    // opción if_tsresol (9)
                    let mut div = 1e6;
                    let mut o = 8;
                    while o + 4 <= body.len() {
                        let (Some(code), Some(ol)) = (u16x(body, o, le), u16x(body, o + 2, le))
                        else {
                            break;
                        };
                        if code == 0 {
                            break;
                        }
                        if code == 9 {
                            if let Some(&r) = body.get(o + 4) {
                                div = if r & 0x80 != 0 {
                                    2f64.powi(i32::from(r & 0x7f))
                                } else {
                                    10f64.powi(i32::from(r))
                                };
                            }
                        }
                        o += 4 + usize::from(ol).div_ceil(4) * 4;
                    }
                    links.push((lt, div));
                }
                6 => {
                    let (Some(iface), Some(hi), Some(lo), Some(cap)) = (
                        u32x(body, 0, le),
                        u32x(body, 4, le),
                        u32x(body, 8, le),
                        u32x(body, 12, le),
                    ) else {
                        break;
                    };
                    let (lt, div) = links.get(iface as usize).copied().unwrap_or((1, 1e6));
                    let ts = ((u64::from(hi) << 32) | u64::from(lo)) as f64 / div;
                    if let Some(d) = body.get(20..20 + cap as usize) {
                        out.push(Packet {
                            ts,
                            link: lt,
                            data: d,
                        });
                    }
                }
                3 => {
                    let lt = links.first().map_or(1, |l| l.0);
                    if let Some(d) = body.get(4..) {
                        out.push(Packet {
                            ts: 0.0,
                            link: lt,
                            data: d,
                        });
                    }
                }
                _ => {}
            }
            p += len;
        }
        return (out, "pcapng", warn);
    }
    let le = matches!(
        b.get(..4),
        Some([0xd4, 0xc3, 0xb2, 0xa1] | [0x4d, 0x3c, 0xb2, 0xa1])
    );
    let nano = matches!(
        b.get(..4),
        Some([0x4d, 0x3c, 0xb2, 0xa1] | [0xa1, 0xb2, 0x3c, 0x4d])
    );
    let link = u32x(b, 20, le).unwrap_or(1) & 0x0fff_ffff;
    let mut p = 24usize;
    while p + 16 <= b.len() && out.len() < max {
        let (Some(s), Some(us), Some(incl)) =
            (u32x(b, p, le), u32x(b, p + 4, le), u32x(b, p + 8, le))
        else {
            break;
        };
        let Some(d) = b.get(p + 16..p + 16 + incl as usize) else {
            warn.push(format!("registro truncado en {p:#x}"));
            break;
        };
        out.push(Packet {
            ts: f64::from(s) + f64::from(us) / if nano { 1e9 } else { 1e6 },
            link,
            data: d,
        });
        p += 16 + incl as usize;
    }
    (out, "pcap", warn)
}

/// Capa de red: (versión, ip_src, ip_dst, proto, payload L4)
fn l3(link: u32, d: &[u8]) -> Option<(String, String, u8, &[u8])> {
    let (et, ip) = match link {
        1 => {
            let mut et = u16::from_be_bytes([*d.get(12)?, *d.get(13)?]);
            let mut o = 14;
            while et == 0x8100 || et == 0x88a8 {
                et = u16::from_be_bytes([*d.get(o + 2)?, *d.get(o + 3)?]);
                o += 4;
            }
            (et, d.get(o..)?)
        }
        113 => (u16::from_be_bytes([*d.get(14)?, *d.get(15)?]), d.get(16..)?),
        276 => (u16::from_be_bytes([*d.first()?, *d.get(1)?]), d.get(20..)?),
        0 => (
            if d.get(4).is_some_and(|v| v >> 4 == 6) {
                0x86dd
            } else {
                0x0800
            },
            d.get(4..)?,
        ),
        101 | 228 | 229 | 12 => (
            if d.first().is_some_and(|v| v >> 4 == 6) {
                0x86dd
            } else {
                0x0800
            },
            d,
        ),
        _ => return None,
    };
    match et {
        0x0800 => {
            let ihl = usize::from(ip.first()? & 0xf) * 4;
            let tot = usize::from(u16::from_be_bytes([*ip.get(2)?, *ip.get(3)?]));
            let proto = *ip.get(9)?;
            let src = Ipv4Addr::new(*ip.get(12)?, *ip.get(13)?, *ip.get(14)?, *ip.get(15)?);
            let dst = Ipv4Addr::new(*ip.get(16)?, *ip.get(17)?, *ip.get(18)?, *ip.get(19)?);
            let end = if tot >= ihl && tot <= ip.len() {
                tot
            } else {
                ip.len()
            };
            Some((src.to_string(), dst.to_string(), proto, ip.get(ihl..end)?))
        }
        0x86dd => {
            let mut nh = *ip.get(6)?;
            let s: [u8; 16] = ip.get(8..24)?.try_into().ok()?;
            let t: [u8; 16] = ip.get(24..40)?.try_into().ok()?;
            let mut o = 40;
            // cabeceras de extensión habituales
            while matches!(nh, 0 | 43 | 60) {
                nh = *ip.get(o)?;
                o += (usize::from(*ip.get(o + 1)?) + 1) * 8;
            }
            Some((
                Ipv6Addr::from(s).to_string(),
                Ipv6Addr::from(t).to_string(),
                nh,
                ip.get(o..)?,
            ))
        }
        _ => None,
    }
}

fn dns_name(b: &[u8], mut o: usize, depth: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    let mut jumps = 0;
    loop {
        let l = *b.get(o)?;
        if l == 0 {
            end.get_or_insert(o + 1);
            break;
        }
        if l & 0xc0 == 0xc0 {
            end.get_or_insert(o + 2);
            o = (usize::from(l & 0x3f) << 8) | usize::from(*b.get(o + 1)?);
            jumps += 1;
            if jumps > 16 || depth > 4 {
                return None;
            }
            continue;
        }
        labels.push(String::from_utf8_lossy(b.get(o + 1..o + 1 + usize::from(l))?).into_owned());
        o += 1 + usize::from(l);
        if labels.len() > 64 {
            return None;
        }
    }
    Some((labels.join("."), end?))
}

/// (es_respuesta, nombre, tipo, respuestas)
fn dns(b: &[u8]) -> Option<(bool, String, u16, Vec<String>)> {
    let flags = u16::from_be_bytes([*b.get(2)?, *b.get(3)?]);
    let qd = u16::from_be_bytes([*b.get(4)?, *b.get(5)?]);
    let an = u16::from_be_bytes([*b.get(6)?, *b.get(7)?]);
    if qd == 0 || qd > 16 {
        return None;
    }
    let (name, mut o) = dns_name(b, 12, 0)?;
    let qtype = u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?]);
    o += 4;
    let mut ans = Vec::new();
    for _ in 0..an.min(32) {
        let (_, n) = dns_name(b, o, 0)?;
        let ty = u16::from_be_bytes([*b.get(n)?, *b.get(n + 1)?]);
        let rl = usize::from(u16::from_be_bytes([*b.get(n + 8)?, *b.get(n + 9)?]));
        let rd = b.get(n + 10..n + 10 + rl)?;
        match (ty, rl) {
            (1, 4) => ans.push(Ipv4Addr::new(rd[0], rd[1], rd[2], rd[3]).to_string()),
            (28, 16) => ans.push(Ipv6Addr::from(<[u8; 16]>::try_from(rd).ok()?).to_string()),
            (5, _) => {
                if let Some((c, _)) = dns_name(b, n + 10, 1) {
                    ans.push(format!("CNAME {c}"));
                }
            }
            _ => {}
        }
        o = n + 10 + rl;
    }
    Some((flags & 0x8000 != 0, name, qtype, ans))
}

/// SNI y ALPN de un ClientHello TLS.
pub fn client_hello(p: &[u8]) -> Option<(Option<String>, Vec<String>, String)> {
    if p.first()? != &0x16 || p.get(5)? != &0x01 {
        return None;
    }
    let ver = format!("{:02x}{:02x}", p.get(9)?, p.get(10)?);
    let mut r = Rd::at(p, 43);
    let sid = usize::from(r.u8()?);
    r.skip(sid)?;
    let cs = usize::from(r.u16be()?);
    r.skip(cs)?;
    let cm = usize::from(r.u8()?);
    r.skip(cm)?;
    let ext_len = usize::from(r.u16be()?);
    let end = (r.pos + ext_len).min(p.len());
    let mut sni = None;
    let mut alpn = Vec::new();
    while r.pos + 4 <= end {
        let ty = r.u16be()?;
        let l = usize::from(r.u16be()?);
        let e = r.bytes(l)?;
        match ty {
            0 => {
                let n = usize::from(u16::from_be_bytes([*e.get(3)?, *e.get(4)?]));
                sni = Some(String::from_utf8_lossy(e.get(5..5 + n)?).into_owned());
            }
            16 => {
                let mut a = Rd::at(e, 2);
                while a.left() > 0 {
                    let n = usize::from(a.u8()?);
                    alpn.push(String::from_utf8_lossy(a.bytes(n)?).into_owned());
                }
            }
            _ => {}
        }
    }
    Some((sni, alpn, ver))
}

fn http_req(p: &[u8]) -> Option<(String, String, Option<String>)> {
    let head = p.get(..p.len().min(4096))?;
    let text = std::str::from_utf8(head).ok().or_else(|| {
        head.iter()
            .position(|&c| c >= 0x80)
            .and_then(|i| std::str::from_utf8(&head[..i]).ok())
    })?;
    let first = text.lines().next()?;
    let mut it = first.split(' ');
    let m = it.next()?;
    if ![
        "GET", "POST", "PUT", "DELETE", "HEAD", "OPTIONS", "PATCH", "CONNECT",
    ]
    .contains(&m)
    {
        return None;
    }
    let path = it.next()?.to_string();
    if !it.next()?.starts_with("HTTP/") {
        return None;
    }
    let host = text.lines().find_map(|l| {
        l.strip_prefix("Host:")
            .or_else(|| l.strip_prefix("host:"))
            .map(|h| h.trim().to_string())
    });
    Some((m.to_string(), path, host))
}

pub fn summarize(b: &[u8], max_packets: usize) -> (Value, Vec<String>) {
    let (pkts, fmt, mut warn) = packets(b, max_packets);
    let mut conv: BTreeMap<(String, String, String), (u64, u64, f64, f64)> = BTreeMap::new();
    let mut protos: BTreeMap<String, u64> = BTreeMap::new();
    let mut dnsq: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let mut sni: BTreeMap<String, (u64, Vec<String>, String)> = BTreeMap::new();
    let mut http = Vec::new();
    let mut hosts: BTreeMap<String, u64> = BTreeMap::new();
    let mut undecoded = 0u64;
    let (mut t0, mut t1) = (f64::MAX, 0f64);
    for p in &pkts {
        if p.ts > 0.0 {
            t0 = t0.min(p.ts);
            t1 = t1.max(p.ts);
        }
        let Some((src, dst, proto, l4)) = l3(p.link, p.data) else {
            undecoded += 1;
            continue;
        };
        *hosts.entry(src.clone()).or_default() += p.data.len() as u64;
        *hosts.entry(dst.clone()).or_default() += p.data.len() as u64;
        let (pname, sp, dp, payload): (&str, u16, u16, &[u8]) = match proto {
            6 if l4.len() >= 20 => {
                let off = usize::from(l4[12] >> 4) * 4;
                (
                    "tcp",
                    u16::from_be_bytes([l4[0], l4[1]]),
                    u16::from_be_bytes([l4[2], l4[3]]),
                    l4.get(off..).unwrap_or(&[]),
                )
            }
            17 if l4.len() >= 8 => (
                "udp",
                u16::from_be_bytes([l4[0], l4[1]]),
                u16::from_be_bytes([l4[2], l4[3]]),
                &l4[8..],
            ),
            1 => ("icmp", 0, 0, &[][..]),
            58 => ("icmpv6", 0, 0, &[][..]),
            _ => ("other", 0, 0, &[][..]),
        };
        let a = format!("{src}:{sp}");
        let z = format!("{dst}:{dp}");
        let key = if a <= z {
            (pname.to_string(), a, z)
        } else {
            (pname.to_string(), z, a)
        };
        let e = conv.entry(key).or_insert((0, 0, p.ts, p.ts));
        e.0 += 1;
        e.1 += p.data.len() as u64;
        e.3 = p.ts;
        let app = if pname == "udp" && (sp == 53 || dp == 53 || sp == 5353 || dp == 5353) {
            if let Some((resp, name, qt, ans)) = dns(payload) {
                let e = dnsq
                    .entry(name)
                    .or_insert_with(|| (format!("{qt}"), vec![]));
                if resp {
                    for a in ans {
                        if !e.1.contains(&a) {
                            e.1.push(a);
                        }
                    }
                }
            }
            "dns"
        } else if pname == "tcp" && !payload.is_empty() {
            if let Some((s, alpn, ver)) = client_hello(payload) {
                let k = s.unwrap_or_else(|| format!("(sin SNI) {dst}"));
                let e = sni.entry(k).or_insert((0, alpn, ver));
                e.0 += 1;
                "tls"
            } else if let Some((m, path, host)) = http_req(payload) {
                if http.len() < 5000 {
                    http.push(json!({ "method": m, "path": path, "host": host, "server": format!("{dst}:{dp}"), "ts": p.ts }));
                }
                "http"
            } else if payload.first() == Some(&0x17) || payload.first() == Some(&0x16) {
                "tls"
            } else {
                pname
            }
        } else if pname == "udp"
            && (dp == 443 || sp == 443)
            && payload.first().is_some_and(|b| b & 0xc0 == 0xc0)
        {
            "quic"
        } else {
            pname
        };
        *protos.entry(app.to_string()).or_default() += 1;
    }
    if undecoded > 0 {
        warn.push(format!(
            "{undecoded} paquetes con capa de enlace/red no soportada"
        ));
    }
    let mut convs: Vec<Value> = conv.into_iter().map(|((p, a, z), (n, by, f, l))| json!({ "proto": p, "a": a, "b": z, "packets": n, "bytes": by, "first": f, "last": l })).collect();
    convs.sort_by(|x, y| y["bytes"].as_u64().cmp(&x["bytes"].as_u64()));
    let conv_total = convs.len();
    let mut top: Vec<(String, u64)> = hosts.into_iter().collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    top.truncate(25);
    let v = json!({
        "format": fmt, "packets": pkts.len(), "truncated_at": if pkts.len() >= max_packets { Some(max_packets) } else { None },
        "duration_s": if t1 > t0 { t1 - t0 } else { 0.0 }, "protocols": protos,
        "conversations": convs.into_iter().take(500).collect::<Vec<_>>(), "conversation_total": conv_total,
        "dns": dnsq.into_iter().map(|(n, (t, a))| json!({ "name": n, "qtype": t, "answers": a })).collect::<Vec<_>>(),
        "tls_sni": sni.into_iter().map(|(h, (n, alpn, v))| json!({ "server_name": h, "client_hellos": n, "alpn": alpn, "record_version": v })).collect::<Vec<_>>(),
        "http_requests": http, "top_hosts": top.into_iter().map(|(h, b)| json!({ "host": h, "bytes": b })).collect::<Vec<_>>(),
    });
    (v, warn)
}
