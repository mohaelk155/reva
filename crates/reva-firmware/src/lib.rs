//! Imágenes de firmware: firmas conocidas → regiones, mapa de entropía,
//! extracción nativa (gzip, xz, lzma, zlib, cpio, tar, zip, uImage) y
//! handoff a herramientas externas (unsquashfs, jefferson, ubireader…).
// Los offsets de las firmas se validan antes de indexar; robustez en tests.
#![allow(clippy::indexing_slicing)]

use reva_artifacts::util::find_all;
use reva_artifacts::{Input, Kind, Report};
use reva_core::evidence::{Coverage, Location};
use serde::Serialize;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Region {
    pub offset: usize,
    /// Longitud conocida por cabecera; si no, hasta la siguiente región.
    pub size: usize,
    pub size_known: bool,
    pub kind: String,
    pub description: String,
    pub details: Value,
}

struct Sig {
    magic: &'static [u8],
    /// offset de la firma respecto al inicio de la región
    delta: usize,
    kind: &'static str,
}

const SIGS: &[Sig] = &[
    Sig {
        magic: b"\x27\x05\x19\x56",
        delta: 0,
        kind: "uimage",
    },
    Sig {
        magic: b"\xd0\x0d\xfe\xed",
        delta: 0,
        kind: "fdt",
    },
    Sig {
        magic: b"hsqs",
        delta: 0,
        kind: "squashfs",
    },
    Sig {
        magic: b"sqsh",
        delta: 0,
        kind: "squashfs_be",
    },
    Sig {
        magic: b"\x1f\x8b\x08",
        delta: 0,
        kind: "gzip",
    },
    Sig {
        magic: b"\xfd7zXZ\x00",
        delta: 0,
        kind: "xz",
    },
    Sig {
        magic: b"\x5d\x00\x00\x80\x00",
        delta: 0,
        kind: "lzma",
    },
    Sig {
        magic: b"BZh",
        delta: 0,
        kind: "bzip2",
    },
    Sig {
        magic: b"\x28\xb5\x2f\xfd",
        delta: 0,
        kind: "zstd",
    },
    Sig {
        magic: b"\x04\x22\x4d\x18",
        delta: 0,
        kind: "lz4",
    },
    Sig {
        magic: b"PK\x03\x04",
        delta: 0,
        kind: "zip",
    },
    Sig {
        magic: b"7z\xbc\xaf\x27\x1c",
        delta: 0,
        kind: "7z",
    },
    Sig {
        magic: b"070701",
        delta: 0,
        kind: "cpio",
    },
    Sig {
        magic: b"070702",
        delta: 0,
        kind: "cpio",
    },
    Sig {
        magic: b"ustar",
        delta: 257,
        kind: "tar",
    },
    Sig {
        magic: b"\x45\x3d\xcd\x28",
        delta: 0,
        kind: "cramfs",
    },
    Sig {
        magic: b"\x85\x19\x01\xe0",
        delta: 0,
        kind: "jffs2",
    },
    Sig {
        magic: b"UBI#",
        delta: 0,
        kind: "ubi",
    },
    Sig {
        magic: b"\x31\x18\x10\x06",
        delta: 0,
        kind: "ubifs",
    },
    Sig {
        magic: b"\x53\xef",
        delta: 1080,
        kind: "ext",
    },
    Sig {
        magic: b"HDR0",
        delta: 0,
        kind: "trx",
    },
    Sig {
        magic: b"ANDROID!",
        delta: 0,
        kind: "android_boot",
    },
    Sig {
        magic: b"\x3a\xff\x26\xed",
        delta: 0,
        kind: "android_sparse",
    },
    Sig {
        magic: b"\x7fELF",
        delta: 0,
        kind: "elf",
    },
    Sig {
        magic: b"-----BEGIN ",
        delta: 0,
        kind: "pem",
    },
    Sig {
        magic: b"_FVH",
        delta: 40,
        kind: "uefi_volume",
    },
    Sig {
        magic: b"\x5a\xa5\xf0\x0f",
        delta: 16,
        kind: "intel_flash_descriptor",
    },
    Sig {
        magic: b"\x78\xda",
        delta: 0,
        kind: "zlib",
    },
    Sig {
        magic: b"\x78\x9c",
        delta: 0,
        kind: "zlib",
    },
];

fn be32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)
        .and_then(|x| x.try_into().ok())
        .map(u32::from_be_bytes)
}
fn le32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)
        .and_then(|x| x.try_into().ok())
        .map(u32::from_le_bytes)
}
fn le64(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 8)
        .and_then(|x| x.try_into().ok())
        .map(u64::from_le_bytes)
}

fn cstr(b: &[u8], o: usize, n: usize) -> String {
    let s = b.get(o..(o + n).min(b.len())).unwrap_or(&[]);
    String::from_utf8_lossy(s.split(|&c| c == 0).next().unwrap_or(&[])).into_owned()
}

/// Valida una firma y devuelve (tamaño si se conoce, descripción, detalles).
fn validate(b: &[u8], off: usize, kind: &str) -> Option<(Option<usize>, String, Value)> {
    let rest = b.get(off..)?;
    match kind {
        "uimage" => {
            let size = be32(rest, 12)? as usize;
            let load = be32(rest, 16)?;
            let ep = be32(rest, 20)?;
            let os = rest.get(28).copied()?;
            let arch = rest.get(29).copied()?;
            let ty = rest.get(30).copied()?;
            let comp = rest.get(31).copied()?;
            let name = cstr(rest, 32, 32);
            if size == 0 || off + 64 + size > b.len() + 64 {
                return None;
            }
            let arch_s = match arch {
                2 => "arm",
                5 => "mips",
                8 => "ppc",
                3 => "x86",
                22 => "arm64",
                21 => "riscv",
                _ => "other",
            };
            let comp_s = ["none", "gzip", "bzip2", "lzma", "lzo", "lz4", "zstd"]
                .get(usize::from(comp))
                .copied()
                .unwrap_or("?");
            let ty_s = match ty {
                2 => "kernel",
                3 => "ramdisk",
                4 => "multi",
                5 => "firmware",
                6 => "script",
                8 => "flat_dt",
                _ => "other",
            };
            Some((
                Some(64 + size),
                format!("uImage {ty_s} '{name}' ({arch_s}, {comp_s})"),
                json!({ "name": name, "data_size": size, "load": format!("{load:#x}"), "entry": format!("{ep:#x}"), "os": os, "arch": arch_s, "type": ty_s, "compression": comp_s, "header_crc": format!("{:#x}", be32(rest, 4)?) }),
            ))
        }
        "fdt" => {
            let total = be32(rest, 4)? as usize;
            let ver = be32(rest, 20)?;
            if !(16..=17).contains(&ver) || total < 40 || total > rest.len() {
                return None;
            }
            Some((
                Some(total),
                format!("device tree (FDT v{ver})"),
                json!({ "totalsize": total, "version": ver }),
            ))
        }
        "squashfs" | "squashfs_be" => {
            let le = kind == "squashfs";
            let r32 = |o| if le { le32(rest, o) } else { be32(rest, o) };
            let inodes = r32(4)?;
            let block = r32(12)?;
            let comp = rest.get(20..22).map(|x| {
                if le {
                    u16::from_le_bytes([x[0], x[1]])
                } else {
                    u16::from_be_bytes([x[0], x[1]])
                }
            })?;
            let major = rest.get(28..30).map(|x| {
                if le {
                    u16::from_le_bytes([x[0], x[1]])
                } else {
                    u16::from_be_bytes([x[0], x[1]])
                }
            })?;
            let used = if le { le64(rest, 40)? } else { 0 } as usize;
            if !(2..=4).contains(&major) || !block.is_power_of_two() || block < 4096 {
                return None;
            }
            let comp_s = ["?", "gzip", "lzma", "lzo", "xz", "lz4", "zstd"]
                .get(usize::from(comp))
                .copied()
                .unwrap_or("?");
            Some((
                (used > 0 && used <= rest.len()).then_some(used),
                format!("SquashFS v{major} ({comp_s}, bloque {block})"),
                json!({ "version": major, "inodes": inodes, "block_size": block, "compression": comp_s, "bytes_used": used, "endian": if le { "little" } else { "big" } }),
            ))
        }
        "gzip" => {
            let flags = rest.get(3).copied()?;
            if flags & 0xe0 != 0 || !matches!(rest.get(9).copied()?, 0..=13 | 255) {
                return None;
            }
            let mtime = le32(rest, 4)?;
            let name = if flags & 8 != 0 {
                Some(cstr(
                    rest,
                    10 + if flags & 4 != 0 {
                        2 + usize::from(u16::from_le_bytes([*rest.get(10)?, *rest.get(11)?]))
                    } else {
                        0
                    },
                    256,
                ))
            } else {
                None
            };
            Some((
                None,
                format!(
                    "gzip{}",
                    name.as_ref().map(|n| format!(" '{n}'")).unwrap_or_default()
                ),
                json!({ "original_name": name, "mtime": mtime }),
            ))
        }
        "xz" => Some((None, "xz".into(), json!({}))),
        "lzma" => {
            let dict = le32(rest, 1)?;
            if !dict.is_power_of_two() || dict < 4096 {
                return None;
            }
            Some((
                None,
                format!("LZMA (diccionario {dict})"),
                json!({ "dict_size": dict, "uncompressed": le64(rest, 5) }),
            ))
        }
        "bzip2" => rest
            .get(3)
            .filter(|c| (b'1'..=b'9').contains(c))
            .map(|_| (None, "bzip2".into(), json!({}))),
        "zip" => rest.get(4..6).map(|v| {
            (
                None,
                "ZIP".into(),
                json!({ "version": u16::from_le_bytes([v[0], v[1]]) }),
            )
        }),
        "cpio" => {
            let name_sz =
                usize::from_str_radix(std::str::from_utf8(rest.get(94..102)?).ok()?, 16).ok()?;
            let first = cstr(rest, 110, name_sz);
            // longitud hasta TRAILER!!!
            let t =
                reva_artifacts::util::find(rest, b"TRAILER!!!").map(|p| (p + 11).div_ceil(4) * 4);
            Some((
                t,
                format!("cpio newc (primera entrada '{first}')"),
                json!({ "first_entry": first }),
            ))
        }
        "tar" => {
            let name = cstr(b, off, 100);
            (!name.is_empty()).then(|| {
                (
                    None,
                    format!("tar (primera entrada '{name}')"),
                    json!({ "first_entry": name }),
                )
            })
        }
        "cramfs" => {
            let size = le32(rest, 4)? as usize;
            (size <= rest.len() && size > 0)
                .then(|| (Some(size), "CramFS".into(), json!({ "size": size })))
        }
        "jffs2" => Some((None, "JFFS2 (nodo)".into(), json!({}))),
        "ubi" => Some((
            None,
            "UBI (cabecera de bloque borrado)".into(),
            json!({ "version": rest.get(4) }),
        )),
        "ubifs" => Some((None, "UBIFS (nodo)".into(), json!({}))),
        "ext" => {
            let blocks = le32(rest, 1024 + 4)? as usize;
            let log = le32(rest, 1024 + 24)?;
            if log > 6 {
                return None;
            }
            let bs = 1024usize << log;
            let size = blocks.checked_mul(bs)?;
            let vol = cstr(rest, 1024 + 120, 16);
            let feat = le32(rest, 1024 + 96)?;
            let fs = if feat & 0x40 != 0 {
                "ext4"
            } else if le32(rest, 1024 + 92)? & 4 != 0 {
                "ext3"
            } else {
                "ext2"
            };
            (size > 0).then(|| {
                (
                    Some(size.min(rest.len())),
                    format!("{fs} '{vol}' ({blocks} bloques de {bs})"),
                    json!({ "fs": fs, "volume": vol, "block_size": bs, "blocks": blocks }),
                )
            })
        }
        "trx" => {
            let len = le32(rest, 4)? as usize;
            (len <= rest.len() && len > 28).then(|| (Some(len), "TRX (Broadcom)".into(), json!({ "length": len, "partitions": [le32(rest, 16), le32(rest, 20), le32(rest, 24)] })))
        }
        "android_boot" => {
            let ks = le32(rest, 8)?;
            let rs = le32(rest, 16)?;
            let page = le32(rest, 36)?;
            Some((
                None,
                format!("Android boot image (kernel {ks} B, ramdisk {rs} B)"),
                json!({ "kernel_size": ks, "ramdisk_size": rs, "page_size": page, "cmdline": cstr(rest, 64, 512) }),
            ))
        }
        "android_sparse" => Some((None, "Android sparse image".into(), json!({}))),
        "elf" => {
            let cls = rest.get(4).copied()?;
            let data = rest.get(5).copied()?;
            if !matches!(cls, 1 | 2) || !matches!(data, 1 | 2) {
                return None;
            }
            let size = match goblin::elf::Elf::parse(rest) {
                Ok(e) => {
                    let sh_end = e.header.e_shoff as usize
                        + usize::from(e.header.e_shnum) * usize::from(e.header.e_shentsize);
                    let ph_end = e
                        .program_headers
                        .iter()
                        .map(|p| (p.p_offset + p.p_filesz) as usize)
                        .max()
                        .unwrap_or(0);
                    Some(sh_end.max(ph_end))
                }
                Err(_) => None,
            };
            let m = rest.get(18..20).map(|x| {
                if data == 1 {
                    u16::from_le_bytes([x[0], x[1]])
                } else {
                    u16::from_be_bytes([x[0], x[1]])
                }
            })?;
            let arch = match m {
                3 => "x86",
                8 => "mips",
                20 => "ppc",
                40 => "arm",
                62 => "x86_64",
                183 => "arm64",
                243 => "riscv",
                _ => "other",
            };
            Some((
                size.filter(|&s| s <= rest.len() && s > 52),
                format!("ELF {}-bit {arch}", if cls == 1 { 32 } else { 64 }),
                json!({ "arch": arch, "machine": m }),
            ))
        }
        "pem" => {
            let label: String = rest
                .get(11..80)?
                .iter()
                .take_while(|&&c| c != b'-' && c != b'\n')
                .map(|&c| c as char)
                .collect();
            let end = reva_artifacts::util::find(rest, format!("-----END {label}-----").as_bytes())
                .map(|e| e + 14 + label.len());
            Some((
                end,
                format!("PEM {label}"),
                json!({ "label": label, "private_key": label.contains("PRIVATE KEY") }),
            ))
        }
        "uefi_volume" => {
            let len = le64(rest, 32)? as usize;
            (len <= rest.len() && len > 0x48).then(|| {
                (
                    Some(len),
                    "volumen de firmware UEFI".into(),
                    json!({ "length": len }),
                )
            })
        }
        "intel_flash_descriptor" => Some((None, "descriptor de flash Intel".into(), json!({}))),
        "zlib" => {
            // validar que descomprime algo
            let mut d = flate2::read::ZlibDecoder::new(rest.get(..rest.len().min(1 << 16))?);
            let mut buf = [0u8; 64];
            let n = d.read(&mut buf).ok()?;
            (n > 0).then(|| (None, "zlib".into(), json!({})))
        }
        "zstd" | "lz4" | "7z" => Some((None, kind.to_string(), json!({}))),
        _ => None,
    }
}

/// Escanea firmas y construye las regiones.
pub fn scan(b: &[u8], max: usize) -> Vec<Region> {
    let mut hits: Vec<(usize, &str)> = Vec::new();
    for s in SIGS {
        for p in find_all(b, s.magic, 20_000) {
            let Some(off) = p.checked_sub(s.delta) else {
                continue;
            };
            hits.push((off, s.kind));
        }
    }
    hits.sort();
    hits.dedup();
    let mut regions: Vec<Region> = Vec::new();
    let mut covered_until = 0usize;
    for (off, kind) in hits {
        if regions.len() >= max {
            break;
        }
        // Dentro de una región de tamaño conocido: es contenido, no región nueva.
        if off < covered_until {
            continue;
        }
        let Some((size, desc, det)) = validate(b, off, kind) else {
            continue;
        };
        if let Some(s) = size {
            covered_until = off + s;
        }
        regions.push(Region {
            offset: off,
            size: size.unwrap_or(0),
            size_known: size.is_some(),
            kind: kind.into(),
            description: desc,
            details: det,
        });
    }
    // Tamaños desconocidos: hasta la siguiente región.
    let n = regions.len();
    for k in 0..n {
        if !regions[k].size_known {
            let next = regions.get(k + 1).map_or(b.len(), |r| r.offset);
            regions[k].size = next.saturating_sub(regions[k].offset);
        }
    }
    regions
}

/// Entropía de Shannon por bloques (0..8).
pub fn entropy_map(b: &[u8], block: usize) -> Vec<(usize, f32)> {
    b.chunks(block.max(256))
        .enumerate()
        .map(|(k, c)| {
            let mut h = [0u32; 256];
            for &x in c {
                h[usize::from(x)] += 1;
            }
            let n = c.len() as f32;
            let e: f32 = h
                .iter()
                .filter(|&&v| v > 0)
                .map(|&v| {
                    let p = v as f32 / n;
                    -p * p.log2()
                })
                .sum();
            (k * block.max(256), e)
        })
        .collect()
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".bat", ".cmd", ""]
    } else {
        &[""]
    };
    std::env::split_paths(&path)
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

/// Herramienta externa para cada tipo que no se extrae de forma nativa.
pub fn handoff(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "squashfs" | "squashfs_be" => (
            "unsquashfs",
            "unsquashfs -d {out} {file}   (o sasquatch para variantes de fabricante)",
        ),
        "jffs2" => ("jefferson", "jefferson -d {out} {file}"),
        "ubi" | "ubifs" => (
            "ubireader_extract_files",
            "ubireader_extract_files -o {out} {file}",
        ),
        "cramfs" => ("cramfsck", "cramfsck -x {out} {file}"),
        "ext" => (
            "debugfs",
            "7z x -o{out} {file}   (o: debugfs -R 'rdump / {out}' {file})",
        ),
        "7z" => ("7z", "7z x -o{out} {file}"),
        "bzip2" => ("bzip2", "bzip2 -dc {file} > {out}/data"),
        "zstd" => ("zstd", "zstd -d {file} -o {out}/data"),
        "lz4" => ("lz4", "lz4 -d {file} {out}/data"),
        "android_sparse" => ("simg2img", "simg2img {file} {out}/raw.img"),
        "uefi_volume" => ("UEFIExtract", "UEFIExtract {file} all"),
        _ => return None,
    })
}

pub fn analyze(b: &[u8]) -> Report {
    let regions = scan(b, 5000);
    let block = (b.len() / 256).clamp(1024, 1 << 20);
    let ent = entropy_map(b, block);
    let high = ent.iter().filter(|(_, e)| *e > 7.5).count();
    let mut rep = Report::new("firmware", "", Value::Null);
    let mut covered = 0usize;
    for r in &regions {
        covered += r.size;
        rep = rep.loc(Location::at_offset(r.offset as u64).fact(r.description.clone()));
    }
    // Huecos: relleno (0xff/0x00) o desconocido
    let mut gaps = Vec::new();
    let mut cur = 0usize;
    for r in &regions {
        if r.offset > cur {
            let g = &b[cur..r.offset];
            let fill = if g.iter().all(|&c| c == 0xff) {
                "erased_0xff"
            } else if g.iter().all(|&c| c == 0) {
                "zeros"
            } else {
                "unknown"
            };
            gaps.push(json!({ "offset": cur, "size": r.offset - cur, "fill": fill }));
        }
        cur = cur.max(r.offset + r.size);
    }
    if cur < b.len() {
        let g = &b[cur..];
        let fill = if g.iter().all(|&c| c == 0xff) {
            "erased_0xff"
        } else if g.iter().all(|&c| c == 0) {
            "zeros"
        } else {
            "unknown"
        };
        gaps.push(json!({ "offset": cur, "size": b.len() - cur, "fill": fill }));
    }
    let unknown_bytes: usize = gaps
        .iter()
        .filter(|g| g["fill"] == "unknown")
        .filter_map(|g| g["size"].as_u64())
        .sum::<u64>() as usize;
    let tools: Vec<Value> = regions
        .iter()
        .filter_map(|r| handoff(&r.kind).map(|(t, cmd)| (r, t, cmd)))
        .map(|(r, t, cmd)| json!({ "offset": r.offset, "kind": r.kind, "tool": t, "available": which(t).is_some(), "command": cmd }))
        .collect();
    if tools.iter().any(|t| t["available"] == false) {
        rep = rep.limit(
            "provider_missing",
            "algunas regiones requieren herramientas externas no instaladas (ver handoff)",
        );
    }
    if unknown_bytes > 0 {
        rep = rep.limit("unclassified", format!("{unknown_bytes} bytes sin firma reconocida (posible cifrado, compresión propietaria o código)"));
    }
    let keys = regions
        .iter()
        .filter(|r| r.details["private_key"] == json!(true))
        .count();
    rep.summary = format!(
        "firmware {} bytes: {} regiones ({}), {high}/{} bloques de alta entropía{}",
        b.len(),
        regions.len(),
        {
            let mut k: Vec<&str> = regions.iter().map(|r| r.kind.as_str()).collect();
            k.dedup();
            k.join(", ")
        },
        ent.len(),
        if keys > 0 {
            format!(", {keys} claves privadas PEM")
        } else {
            String::new()
        }
    );
    rep.data = json!({
        "size": b.len(), "sha256": reva_artifacts::util::sha256(b), "regions": regions, "gaps": gaps,
        "entropy": { "block_size": block, "high_entropy_blocks": high, "blocks": ent.iter().map(|(o, e)| json!([o, (e * 100.0).round() / 100.0])).collect::<Vec<_>>() },
        "handoff": tools, "coverage_bytes": covered.min(b.len()),
    });
    rep.coverage = if unknown_bytes == 0 {
        Coverage::complete(regions.len() as u64)
    } else {
        Coverage::unknown(format!("{unknown_bytes} bytes sin clasificar"))
    };
    rep
}

#[derive(Debug, Clone, Serialize)]
pub struct Extracted {
    pub path: String,
    pub from_offset: usize,
    pub kind: String,
    pub size: u64,
}

/// Ruta segura dentro de `root` (sin `..`, sin absolutas).
fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for c in Path::new(rel.trim_start_matches('/')).components() {
        match c {
            Component::Normal(x) => p.push(x),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (p != root).then_some(p)
}

/// Lee hasta EOF o error conservando lo ya descomprimido (tolera basura final).
fn read_tolerant(mut r: impl Read, max: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 << 10];
    while out.len() < max {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
        }
    }
    out.truncate(max);
    out
}

fn decompress(kind: &str, data: &[u8], max: usize) -> Option<Vec<u8>> {
    let out = match kind {
        "gzip" => read_tolerant(flate2::read::GzDecoder::new(data), max),
        "zlib" => read_tolerant(flate2::read::ZlibDecoder::new(data), max),
        "xz" | "lzma" => {
            let mut out = Vec::new();
            let mut r = std::io::BufReader::new(data);
            let _ = if kind == "xz" {
                lzma_rs::xz_decompress(&mut r, &mut out)
            } else {
                lzma_rs::lzma_decompress(&mut r, &mut out)
            };
            out.truncate(max);
            out
        }
        _ => return None,
    };
    (!out.is_empty()).then_some(out)
}

fn unpack_cpio(b: &[u8], dir: &Path, out: &mut Vec<Extracted>, base: usize) -> usize {
    let mut p = 0usize;
    let mut n = 0;
    while p + 110 <= b.len() && n < 100_000 {
        if !(b[p..].starts_with(b"070701") || b[p..].starts_with(b"070702")) {
            break;
        }
        let hx = |o: usize| {
            std::str::from_utf8(&b[p + o..p + o + 8])
                .ok()
                .and_then(|s| usize::from_str_radix(s, 16).ok())
        };
        let (Some(mode), Some(fsize), Some(nsize)) = (hx(14), hx(54), hx(94)) else {
            break;
        };
        let name = cstr(b, p + 110, nsize);
        let data_start = (p + 110 + nsize).div_ceil(4) * 4;
        let data_end = data_start + fsize;
        if name == "TRAILER!!!" || data_end > b.len() {
            break;
        }
        if let Some(t) = safe_join(dir, &name) {
            match mode & 0o170000 {
                0o040000 => {
                    let _ = std::fs::create_dir_all(&t);
                }
                0o100000 => {
                    if let Some(par) = t.parent() {
                        let _ = std::fs::create_dir_all(par);
                    }
                    if std::fs::write(&t, &b[data_start..data_end]).is_ok() {
                        out.push(Extracted {
                            path: t.to_string_lossy().into_owned(),
                            from_offset: base + p,
                            kind: "cpio_entry".into(),
                            size: fsize as u64,
                        });
                        n += 1;
                    }
                }
                _ => {} // enlaces/dispositivos: no se crean
            }
        }
        p = data_end.div_ceil(4) * 4;
    }
    n
}

fn unpack_tar(b: &[u8], dir: &Path, out: &mut Vec<Extracted>, base: usize) -> usize {
    let mut p = 0usize;
    let mut n = 0;
    while p + 512 <= b.len() && n < 100_000 {
        let name = cstr(b, p, 100);
        if name.is_empty() {
            break;
        }
        let prefix = cstr(b, p + 345, 155);
        let full = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let size = usize::from_str_radix(cstr(b, p + 124, 12).trim(), 8).unwrap_or(0);
        let ty = b[p + 156];
        let ds = p + 512;
        if ds + size > b.len() {
            break;
        }
        if let Some(t) = safe_join(dir, &full) {
            if ty == b'5' {
                let _ = std::fs::create_dir_all(&t);
            } else if ty == b'0' || ty == 0 {
                if let Some(par) = t.parent() {
                    let _ = std::fs::create_dir_all(par);
                }
                if std::fs::write(&t, &b[ds..ds + size]).is_ok() {
                    out.push(Extracted {
                        path: t.to_string_lossy().into_owned(),
                        from_offset: base + p,
                        kind: "tar_entry".into(),
                        size: size as u64,
                    });
                    n += 1;
                }
            }
        }
        p = ds + size.div_ceil(512) * 512;
    }
    n
}

fn unpack_zip(b: &[u8], dir: &Path, out: &mut Vec<Extracted>, base: usize) -> usize {
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(b)) else {
        return 0;
    };
    let mut n = 0;
    for k in 0..z.len().min(100_000) {
        let Ok(mut f) = z.by_index(k) else { continue };
        let Some(name) = f.enclosed_name() else {
            continue;
        };
        let Some(t) = safe_join(dir, &name.to_string_lossy()) else {
            continue;
        };
        if f.is_dir() {
            let _ = std::fs::create_dir_all(&t);
            continue;
        }
        if let Some(par) = t.parent() {
            let _ = std::fs::create_dir_all(par);
        }
        let mut v = Vec::new();
        if f.by_ref().take(256 << 20).read_to_end(&mut v).is_ok() && std::fs::write(&t, &v).is_ok()
        {
            out.push(Extracted {
                path: t.to_string_lossy().into_owned(),
                from_offset: base,
                kind: "zip_entry".into(),
                size: v.len() as u64,
            });
            n += 1;
        }
    }
    n
}

/// Extrae regiones a `out_dir` (recursivo, profundidad ≤ 3).
pub fn extract(b: &[u8], out_dir: &Path) -> Result<Value, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let mut out = Vec::new();
    let mut pending = Vec::new();
    extract_rec(b, out_dir, 0, 0, &mut out, &mut pending);
    Ok(json!({ "output": out_dir.to_string_lossy(), "extracted": out, "handoff": pending }))
}

fn extract_rec(
    b: &[u8],
    dir: &Path,
    base: usize,
    depth: usize,
    out: &mut Vec<Extracted>,
    pending: &mut Vec<Value>,
) {
    if depth > 3 || out.len() > 200_000 {
        return;
    }
    let regions = scan(b, 2000);
    for r in &regions {
        // Solo regiones "contenedoras"; los ELF/PEM se carvean tal cual.
        let data = &b[r.offset..(r.offset + r.size).min(b.len())];
        let tag = format!("{:08x}_{}", base + r.offset, r.kind);
        let carve = dir.join(format!("{tag}.bin"));
        if std::fs::write(&carve, data).is_ok() {
            out.push(Extracted {
                path: carve.to_string_lossy().into_owned(),
                from_offset: base + r.offset,
                kind: r.kind.clone(),
                size: data.len() as u64,
            });
        }
        let sub = dir.join(format!("{tag}.d"));
        match r.kind.as_str() {
            "gzip" | "zlib" | "xz" | "lzma" => {
                if let Some(d) = decompress(&r.kind, data, 512 << 20) {
                    let _ = std::fs::create_dir_all(&sub);
                    let p = sub.join("data");
                    if std::fs::write(&p, &d).is_ok() {
                        out.push(Extracted {
                            path: p.to_string_lossy().into_owned(),
                            from_offset: base + r.offset,
                            kind: format!("{}_decompressed", r.kind),
                            size: d.len() as u64,
                        });
                    }
                    extract_rec(&d, &sub, base + r.offset, depth + 1, out, pending);
                }
            }
            "uimage" => {
                let payload = &data[64.min(data.len())..];
                let comp = r.details["compression"].as_str().unwrap_or("none");
                let _ = std::fs::create_dir_all(&sub);
                let dec = match comp {
                    "gzip" => decompress("gzip", payload, 512 << 20),
                    "lzma" => decompress("lzma", payload, 512 << 20),
                    _ => Some(payload.to_vec()),
                };
                if let Some(d) = dec {
                    let p = sub.join("payload");
                    if std::fs::write(&p, &d).is_ok() {
                        out.push(Extracted {
                            path: p.to_string_lossy().into_owned(),
                            from_offset: base + r.offset + 64,
                            kind: "uimage_payload".into(),
                            size: d.len() as u64,
                        });
                    }
                }
            }
            "cpio" => {
                let _ = std::fs::create_dir_all(&sub);
                unpack_cpio(data, &sub, out, base + r.offset);
            }
            "tar" => {
                let _ = std::fs::create_dir_all(&sub);
                unpack_tar(data, &sub, out, base + r.offset);
            }
            "zip" => {
                let _ = std::fs::create_dir_all(&sub);
                unpack_zip(data, &sub, out, base + r.offset);
            }
            k => {
                if let Some((tool, cmd)) = handoff(k) {
                    let available = which(tool);
                    pending.push(json!({
                        "offset": base + r.offset, "kind": k, "file": carve.to_string_lossy(), "tool": tool, "available": available.is_some(),
                        "command": cmd.replace("{file}", &carve.to_string_lossy()).replace("{out}", &sub.to_string_lossy()),
                    }));
                }
            }
        }
    }
}

/// Hallazgos rápidos en ficheros extraídos (/etc/shadow, claves, etc.).
pub fn triage_extracted(files: &[Extracted]) -> Vec<Value> {
    let mut v = Vec::new();
    for f in files {
        let p = f.path.replace('\\', "/");
        let Ok(b) = std::fs::read(&f.path) else {
            continue;
        };
        if p.ends_with("/etc/shadow") || p.ends_with("/etc/passwd") {
            for line in String::from_utf8_lossy(&b).lines() {
                let parts: Vec<&str> = line.split(':').collect();
                if let (Some(u), Some(h)) = (parts.first(), parts.get(1)) {
                    if h.starts_with('$') || (h.len() == 13 && !h.contains('*')) {
                        let alg = match h.split('$').nth(1) {
                            Some("1") => "md5crypt",
                            Some("5") => "sha256crypt",
                            Some("6") => "sha512crypt",
                            Some("y") => "yescrypt",
                            _ => "des/otro",
                        };
                        v.push(json!({ "kind": "password_hash", "file": p, "user": u, "algorithm": alg }));
                    } else if h.is_empty() {
                        v.push(json!({ "kind": "empty_password", "file": p, "user": u }));
                    }
                }
            }
        }
        if reva_artifacts::util::find(&b, b"PRIVATE KEY-----").is_some() {
            v.push(json!({ "kind": "private_key", "file": p }));
        }
        if p.contains("/etc/init.d/") || p.ends_with("/etc/inittab") || p.ends_with("rcS") {
            for line in String::from_utf8_lossy(&b)
                .lines()
                .filter(|l| l.contains("telnetd") || l.contains("dropbear") || l.contains("httpd"))
            {
                v.push(json!({ "kind": "service_started", "file": p, "line": line.trim() }));
            }
        }
    }
    v
}

pub fn inspect(i: &Input) -> Result<Report, String> {
    Ok(analyze(&i.bytes))
}

/// Firmware: cualquier binario no reconocido con regiones dentro. Se usa
/// cuando se pide explícitamente o por extensión típica.
pub fn sniff(i: &Input) -> bool {
    let e = i.ext();
    matches!(
        e.as_str(),
        "bin" | "img" | "fw" | "trx" | "chk" | "uimage" | "itb" | "rom"
    ) || i.bytes.starts_with(b"\x27\x05\x19\x56")
        || i.bytes.starts_with(b"HDR0")
}

pub fn kinds() -> Vec<Kind> {
    vec![Kind {
        id: "firmware",
        title: "Firmware image (regions, entropy, extraction)",
        inspect,
        sniff,
    }]
}

/// Lectura de la región N como Input (para pasarla a otros inspectores).
pub fn region_bytes<'a>(b: &'a [u8], r: &Region) -> &'a [u8] {
    &b[r.offset.min(b.len())..(r.offset + r.size).min(b.len())]
}
