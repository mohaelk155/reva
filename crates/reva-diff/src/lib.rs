//! Diff entre dos versiones de un binario.
//!
//! Emparejado de funciones, de más fiable a menos:
//! 1. **Nombre** único en ambos lados: símbolos y, sobre todo, métodos ObjC
//!    `-[Clase selector]`, que son estables entre builds aunque el binario esté stripped.
//! 2. **Hash normalizado** idéntico y único (instrucciones con los desplazamientos
//!    PC-relativos y offsets de página enmascarados: inmune a que el código se mueva).
//! 3. **Propagación** por el grafo de llamadas: los llamados en la misma posición
//!    desde funciones ya emparejadas, y el único llamante sin emparejar.
//! 4. **Firma** única: strings usadas + llamadas a imports/funciones con nombre.
//! 5. **Parecido** (histograma de mnemónicos ≥ 0,85, mismo nº de bloques).
//!
//! Además: strings, clases, métodos, y constantes/claves criptográficas nuevas o eliminadas.

use reva_analysis::{Analysis, Function, StringKind, XrefKind};
use reva_core::Va;
use reva_macho::objc::ObjcMetadata;
use reva_macho::MachO;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// Un lado del diff.
pub struct Side<'s, 'a> {
    pub img: &'s MachO<'a>,
    pub objc: &'s ObjcMetadata,
    pub an: &'s Analysis,
    pub file: String,
}

fn hex_va<S: serde::Serializer>(v: &Va, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{v:#x}"))
}

#[derive(Debug, Clone, Serialize)]
pub struct FuncRef {
    #[serde(serialize_with = "hex_va")]
    pub addr: Va,
    pub name: String,
    pub size: u64,
    pub insns: usize,
    pub blocks: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Pair {
    pub a: FuncRef,
    pub b: FuncRef,
    /// name · hash · callgraph · signature · similar
    pub how: &'static str,
    /// 0–1 (1 = idéntica tras normalizar).
    pub similarity: f32,
    pub changed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StrRef {
    pub value: String,
    #[serde(serialize_with = "hex_va")]
    pub addr: Va,
    pub category: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClassChange {
    pub class: String,
    /// added · removed · changed
    pub status: &'static str,
    pub methods_added: Vec<String>,
    pub methods_removed: Vec<String>,
    pub ivars_added: Vec<String>,
    pub ivars_removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SecretChange {
    /// added · removed
    pub status: &'static str,
    pub kind: String,
    pub title: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub functions_a: usize,
    pub functions_b: usize,
    pub identical: usize,
    pub changed: usize,
    pub added: usize,
    pub removed: usize,
    pub strings_added: usize,
    pub strings_removed: usize,
    pub classes_added: usize,
    pub classes_removed: usize,
    pub classes_changed: usize,
    pub secrets_changed: usize,
    /// Parecido global 0–1 (proporción de código sin cambios).
    pub similarity: f32,
    pub by_method: BTreeMap<&'static str, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffResult {
    pub file_a: String,
    pub file_b: String,
    pub summary: Summary,
    /// Emparejadas con cambios, de más a menos cambio (ponderado por tamaño).
    pub changed: Vec<Pair>,
    /// Emparejadas idénticas.
    pub identical: Vec<Pair>,
    pub added: Vec<FuncRef>,
    pub removed: Vec<FuncRef>,
    pub strings_added: Vec<StrRef>,
    pub strings_removed: Vec<StrRef>,
    pub classes: Vec<ClassChange>,
    pub secrets: Vec<SecretChange>,
    pub ms: f64,
}

// ------------------------------------------------------------------ huellas

struct Info {
    start: Va,
    name: String,
    named: bool,
    size: u64,
    insns: usize,
    blocks: usize,
    hash: u64,
    hist: Vec<(u32, u32)>,
    hist_total: u32,
    /// Llamadas a funciones locales, en orden de sitio de llamada.
    calls: Vec<Va>,
    sig: u64,
}

const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

fn is_x86(img: &MachO) -> bool {
    matches!(img.arch(), reva_core::Arch::X86 | reva_core::Arch::X86_64)
}

/// Palabra normalizada de una instrucción x86: 11 bits altos = mnemónico
/// (clase, para el histograma); el resto = operandos, con las direcciones
/// (destinos, desplazamientos RIP) enmascaradas si dependen del layout.
fn x86_word(mnem: &str, ops: &str, relocatable: bool) -> u32 {
    let hm = fnv_str(FNV0, mnem);
    let ops_norm: String = if relocatable {
        // Quita números: el destino/desplazamiento cambia al recompilar.
        let mut out = String::new();
        let mut in_num = false;
        for ch in ops.chars() {
            if ch.is_ascii_hexdigit() || ch == 'x' {
                if !in_num {
                    out.push('#');
                }
                in_num = true;
            } else {
                in_num = false;
                out.push(ch);
            }
        }
        out
    } else {
        ops.to_string()
    };
    let ho = fnv_str(FNV0, &ops_norm);
    (((hm & 0x7ff) as u32) << 21) | ((ho & 0x1f_ffff) as u32)
}

fn x86_words(img: &MachO, blocks: &[&reva_analysis::model::Block]) -> Vec<u32> {
    let mut out = Vec::new();
    for b in blocks {
        let mut pc = b.start;
        while pc < b.end {
            let Some(i) = reva_analysis::x86::insn_at(img, pc) else {
                break;
            };
            let reloc = i.mem.is_some() || !matches!(i.flow, reva_arch::x86::XFlow::Seq);
            out.push(x86_word(&i.mnemonic, &i.operands, reloc));
            pc += u64::from(i.len.max(1));
        }
    }
    out
}
fn fnv(h: u64, x: u64) -> u64 {
    let mut h = h;
    for b in x.to_le_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    h
}
fn fnv_str(h: u64, s: &str) -> u64 {
    let mut h = h;
    for b in s.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    fnv(h, 0xff)
}

/// Enmascara lo que cambia al mover el código: desplazamientos de saltos,
/// ADR/ADRP, literales, y el offset de página tras ADRP.
pub fn normalize(words: &[u32]) -> Vec<u32> {
    let mut adrp_regs: u32 = 0; // bit n = xn viene de ADRP
    words
        .iter()
        .map(|&w| {
            let rd = w & 0x1f;
            let rn = (w >> 5) & 0x1f;
            let out = if w & 0x7c00_0000 == 0x1400_0000 {
                w & 0xfc00_0000 // B / BL
            } else if w & 0xff00_0010 == 0x5400_0000 || w & 0x7e00_0000 == 0x3400_0000 {
                w & 0xff00_001f // B.cond / CBZ / CBNZ
            } else if w & 0x7e00_0000 == 0x3600_0000 {
                w & 0xfff8_001f // TBZ/TBNZ
            } else if w & 0x1f00_0000 == 0x1000_0000 {
                w & 0x9f00_001f // ADR/ADRP
            } else if w & 0x3b00_0000 == 0x1800_0000 {
                w & 0xff00_001f // LDR (literal)
            } else if adrp_regs & (1 << rn) != 0
                && (w & 0x7f80_0000 == 0x1100_0000 || w & 0x3b00_0000 == 0x3900_0000)
            {
                w & !(0xfff << 10) // ADD imm / LDR-STR (offset sin signo) sobre página de ADRP
            } else {
                w
            };
            if w & 0x9f00_0000 == 0x9000_0000 {
                adrp_regs |= 1 << rd;
            } else if rd != 31 && w & 0x1f00_0000 != 0x1000_0000 {
                // Cualquier otra escritura en rd lo "limpia" (aproximación).
                if !(w & 0x3b00_0000 == 0x3900_0000 && (w >> 22) & 1 == 0) {
                    adrp_regs &= !(1 << rd);
                }
            }
            out
        })
        .collect()
}

fn is_generic(name: &str) -> bool {
    name.starts_with("sub_")
        || name.starts_with("j_sub_")
        || name.starts_with("loc_")
        || name.is_empty()
}

fn infos(s: &Side) -> Vec<Info> {
    let a = s.an;
    let stub_names: HashMap<Va, &str> = a
        .stubs
        .iter()
        .map(|x| (x.address, x.name.as_str()))
        .collect();
    a.functions
        .iter()
        .map(|f| {
            let mut blocks: Vec<_> = f.blocks.iter().collect();
            blocks.sort_by_key(|b| b.start);
            let norm = if is_x86(s.img) {
                x86_words(s.img, &blocks)
            } else {
                let mut words = Vec::with_capacity(f.insn_count);
                for b in &blocks {
                    let mut pc = b.start;
                    while pc < b.end {
                        if let Some(w) = s.img.read_u32(pc) {
                            words.push(w);
                        }
                        pc += 4;
                    }
                }
                normalize(&words)
            };
            let hash = norm.iter().fold(FNV0, |h, &w| fnv(h, u64::from(w)));
            // Histograma por clase de instrucción (11 bits altos ≈ mnemónico + forma).
            let mut hm: HashMap<u32, u32> = HashMap::new();
            for w in &norm {
                *hm.entry(w >> 21).or_default() += 1;
            }
            let mut hist: Vec<(u32, u32)> = hm.into_iter().collect();
            hist.sort_unstable();
            let hist_total = norm.len() as u32;
            // Llamadas en orden y firma (strings + destinos con nombre).
            let mut xs: Vec<_> = a.xrefs_from_range(f.start, f.end).iter().collect();
            xs.sort_by_key(|x| x.from);
            let mut calls = Vec::new();
            let mut sig_items: BTreeSet<String> = BTreeSet::new();
            for x in &xs {
                if matches!(
                    x.kind,
                    XrefKind::Call | XrefKind::TailCall | XrefKind::ObjcMsgSend
                ) {
                    if let Some(n) = stub_names.get(&x.to) {
                        sig_items.insert(format!("i:{n}"));
                    } else if let Some(g) = a.function(x.to) {
                        calls.push(g.start);
                        if !is_generic(&g.name) {
                            sig_items.insert(format!("f:{}", g.name));
                        }
                    }
                } else if let Some(st) = a.string_at(x.to) {
                    sig_items.insert(format!("s:{}", st.value));
                }
            }
            let sig = if sig_items.is_empty() {
                0
            } else {
                sig_items.iter().fold(FNV0, |h, s| fnv_str(h, s))
            };
            Info {
                start: f.start,
                name: f.name.clone(),
                named: !is_generic(&f.name),
                size: f.size(),
                insns: f.insn_count,
                blocks: f.blocks.len(),
                hash,
                hist,
                hist_total,
                calls,
                sig,
            }
        })
        .collect()
}

fn similarity(a: &Info, b: &Info) -> f32 {
    if a.hash == b.hash {
        return 1.0;
    }
    let (mut i, mut j, mut common) = (0, 0, 0u32);
    while i < a.hist.len() && j < b.hist.len() {
        let (ka, ca) = a.hist.get(i).copied().unwrap_or_default();
        let (kb, cb) = b.hist.get(j).copied().unwrap_or_default();
        match ka.cmp(&kb) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                common += ca.min(cb);
                i += 1;
                j += 1;
            }
        }
    }
    let tot = a.hist_total + b.hist_total;
    // Nunca 1.0 si el hash difiere.
    if tot == 0 {
        0.0
    } else {
        (2.0 * common as f32 / tot as f32).min(0.999)
    }
}

fn fref(i: &Info) -> FuncRef {
    FuncRef {
        addr: i.start,
        name: i.name.clone(),
        size: i.size,
        insns: i.insns,
        blocks: i.blocks,
    }
}

/// Compara dos binarios ya analizados.
pub fn diff(a: &Side, b: &Side) -> DiffResult {
    let t0 = std::time::Instant::now();
    let (ia, ib) = std::thread::scope(|sc| {
        let ha = sc.spawn(|| infos(a));
        let ib = infos(b);
        (ha.join().unwrap_or_default(), ib)
    });
    let pos_a: HashMap<Va, usize> = ia.iter().enumerate().map(|(i, f)| (f.start, i)).collect();
    let pos_b: HashMap<Va, usize> = ib.iter().enumerate().map(|(i, f)| (f.start, i)).collect();
    let mut ma: Vec<Option<usize>> = vec![None; ia.len()];
    let mut mb: Vec<Option<usize>> = vec![None; ib.len()];
    let mut how: Vec<&'static str> = vec![""; ia.len()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut link = |x: usize,
                    y: usize,
                    h: &'static str,
                    ma: &mut Vec<Option<usize>>,
                    mb: &mut Vec<Option<usize>>,
                    q: &mut VecDeque<usize>| {
        if ma.get(x).copied().flatten().is_some() || mb.get(y).copied().flatten().is_some() {
            return;
        }
        if let Some(s) = ma.get_mut(x) {
            *s = Some(y);
        }
        if let Some(s) = mb.get_mut(y) {
            *s = Some(x);
        }
        if let Some(s) = how.get_mut(x) {
            *s = h;
        }
        q.push_back(x);
    };
    // Índices únicos por clave.
    fn unique<K: std::hash::Hash + Eq + Clone>(
        it: impl Iterator<Item = (K, usize)>,
    ) -> HashMap<K, usize> {
        let mut m: HashMap<K, Option<usize>> = HashMap::new();
        for (k, i) in it {
            m.entry(k).and_modify(|v| *v = None).or_insert(Some(i));
        }
        m.into_iter()
            .filter_map(|(k, v)| v.map(|i| (k, i)))
            .collect()
    }
    // 1. Nombres.
    let na = unique(
        ia.iter()
            .enumerate()
            .filter(|(_, f)| f.named)
            .map(|(i, f)| (f.name.clone(), i)),
    );
    let nb = unique(
        ib.iter()
            .enumerate()
            .filter(|(_, f)| f.named)
            .map(|(i, f)| (f.name.clone(), i)),
    );
    let mut keys: Vec<&String> = na.keys().collect();
    keys.sort();
    for k in keys {
        if let (Some(&x), Some(&y)) = (na.get(k), nb.get(k)) {
            link(x, y, "name", &mut ma, &mut mb, &mut queue);
        }
    }
    // 2. Hash normalizado único (funciones de más de 2 instrucciones).
    let rounds = |ma: &Vec<Option<usize>>,
                  mb: &Vec<Option<usize>>,
                  key: &dyn Fn(&Info) -> Option<u64>|
     -> Vec<(usize, usize)> {
        let ha = unique(
            ia.iter()
                .enumerate()
                .filter(|(i, _)| ma.get(*i).copied().flatten().is_none())
                .filter_map(|(i, f)| key(f).map(|k| (k, i))),
        );
        let hb = unique(
            ib.iter()
                .enumerate()
                .filter(|(i, _)| mb.get(*i).copied().flatten().is_none())
                .filter_map(|(i, f)| key(f).map(|k| (k, i))),
        );
        let mut v: Vec<(usize, usize)> = ha
            .iter()
            .filter_map(|(k, &x)| hb.get(k).map(|&y| (x, y)))
            .collect();
        v.sort_unstable();
        v
    };
    for (x, y) in rounds(&ma, &mb, &|f: &Info| (f.insns > 2).then_some(f.hash)) {
        link(x, y, "hash", &mut ma, &mut mb, &mut queue);
    }
    // 3–4. Propagación por llamadas y firmas, hasta punto fijo.
    let callers = |inf: &[Info], pos: &HashMap<Va, usize>| -> Vec<Vec<usize>> {
        let mut c: Vec<Vec<usize>> = vec![vec![]; inf.len()];
        for (i, f) in inf.iter().enumerate() {
            for t in &f.calls {
                if let Some(&j) = pos.get(t) {
                    if let Some(v) = c.get_mut(j) {
                        if !v.contains(&i) {
                            v.push(i);
                        }
                    }
                }
            }
        }
        c
    };
    let ca = callers(&ia, &pos_a);
    let cb = callers(&ib, &pos_b);
    loop {
        let before = ma.iter().filter(|m| m.is_some()).count();
        while let Some(x) = queue.pop_front() {
            let Some(y) = ma.get(x).copied().flatten() else {
                continue;
            };
            let (Some(fa), Some(fb)) = (ia.get(x), ib.get(y)) else {
                continue;
            };
            // Llamados en la misma posición.
            let la: Vec<usize> = fa
                .calls
                .iter()
                .filter_map(|t| pos_a.get(t).copied())
                .collect();
            let lb: Vec<usize> = fb
                .calls
                .iter()
                .filter_map(|t| pos_b.get(t).copied())
                .collect();
            if la.len() == lb.len() {
                for (&p, &q) in la.iter().zip(&lb) {
                    if ma.get(p).copied().flatten().is_none()
                        && mb.get(q).copied().flatten().is_none()
                    {
                        if let (Some(f1), Some(f2)) = (ia.get(p), ib.get(q)) {
                            if similarity(f1, f2) >= 0.5 {
                                link(p, q, "callgraph", &mut ma, &mut mb, &mut queue);
                            }
                        }
                    }
                }
            }
            // Único llamante sin emparejar en cada lado.
            let ua: Vec<usize> = ca
                .get(x)
                .map(|v| {
                    v.iter()
                        .copied()
                        .filter(|&c| ma.get(c).copied().flatten().is_none())
                        .collect()
                })
                .unwrap_or_default();
            let ub: Vec<usize> = cb
                .get(y)
                .map(|v| {
                    v.iter()
                        .copied()
                        .filter(|&c| mb.get(c).copied().flatten().is_none())
                        .collect()
                })
                .unwrap_or_default();
            if let ([p], [q]) = (ua.as_slice(), ub.as_slice()) {
                if let (Some(f1), Some(f2)) = (ia.get(*p), ib.get(*q)) {
                    if similarity(f1, f2) >= 0.5 {
                        link(*p, *q, "callgraph", &mut ma, &mut mb, &mut queue);
                    }
                }
            }
        }
        for (x, y) in rounds(&ma, &mb, &|f: &Info| (f.sig != 0).then_some(f.sig)) {
            link(x, y, "signature", &mut ma, &mut mb, &mut queue);
        }
        for (x, y) in rounds(&ma, &mb, &|f: &Info| (f.insns > 2).then_some(f.hash)) {
            link(x, y, "hash", &mut ma, &mut mb, &mut queue);
        }
        if ma.iter().filter(|m| m.is_some()).count() == before && queue.is_empty() {
            break;
        }
    }
    // 5. Parecido (por nº de bloques, solo si quedan pocas).
    let ra: Vec<usize> = (0..ia.len())
        .filter(|&i| ma.get(i).copied().flatten().is_none())
        .collect();
    let rb: Vec<usize> = (0..ib.len())
        .filter(|&i| mb.get(i).copied().flatten().is_none())
        .collect();
    if ra.len() * rb.len() <= 4_000_000 {
        let mut by_blocks: HashMap<usize, Vec<usize>> = HashMap::new();
        for &j in &rb {
            if let Some(f) = ib.get(j) {
                by_blocks.entry(f.blocks).or_default().push(j);
            }
        }
        let mut cands: Vec<(u32, usize, usize)> = Vec::new();
        for &i in &ra {
            let Some(f) = ia.get(i) else { continue };
            if f.insns < 4 {
                continue;
            }
            for &j in by_blocks.get(&f.blocks).map(Vec::as_slice).unwrap_or(&[]) {
                if let Some(g) = ib.get(j) {
                    let s = similarity(f, g);
                    if s >= 0.85 {
                        cands.push(((s * 1_000_000.0) as u32, i, j));
                    }
                }
            }
        }
        cands.sort_unstable_by(|a, b| b.cmp(a));
        for (_, i, j) in cands {
            link(i, j, "similar", &mut ma, &mut mb, &mut queue);
        }
    }

    // Resultados de funciones.
    let mut changed = Vec::new();
    let mut identical = Vec::new();
    let mut by_method: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut same_insns = 0usize;
    for (x, m) in ma.iter().enumerate() {
        let Some(y) = *m else { continue };
        let (Some(fa), Some(fb)) = (ia.get(x), ib.get(y)) else {
            continue;
        };
        let h = how.get(x).copied().unwrap_or("");
        *by_method.entry(h).or_default() += 1;
        let sim = similarity(fa, fb);
        let p = Pair {
            a: fref(fa),
            b: fref(fb),
            how: h,
            similarity: sim,
            changed: fa.hash != fb.hash,
        };
        if p.changed {
            same_insns += (sim * fa.insns.min(fb.insns) as f32) as usize;
            changed.push(p);
        } else {
            same_insns += fa.insns;
            identical.push(p);
        }
    }
    changed.sort_by(|p, q| {
        let w = |x: &Pair| (1.0 - x.similarity) * (x.a.insns.max(x.b.insns) as f32).sqrt();
        w(q).total_cmp(&w(p))
    });
    let added: Vec<FuncRef> = ib
        .iter()
        .enumerate()
        .filter(|(j, _)| mb.get(*j).copied().flatten().is_none())
        .map(|(_, f)| fref(f))
        .collect();
    let removed: Vec<FuncRef> = ia
        .iter()
        .enumerate()
        .filter(|(i, _)| ma.get(*i).copied().flatten().is_none())
        .map(|(_, f)| fref(f))
        .collect();
    let total_insns = ia
        .iter()
        .map(|f| f.insns)
        .sum::<usize>()
        .max(ib.iter().map(|f| f.insns).sum::<usize>())
        .max(1);

    // Strings.
    let strs = |s: &Side| -> BTreeMap<String, StrRef> {
        let mut m = BTreeMap::new();
        for x in s.an.strings.iter().filter(|x| {
            !s.an.is_cfstring_backing(x)
                && !matches!(
                    x.kind,
                    StringKind::ObjcMethName | StringKind::ObjcClassName | StringKind::ObjcMethType
                )
        }) {
            m.entry(x.value.clone()).or_insert(StrRef {
                value: x.value.clone(),
                addr: x.address,
                category: format!("{:?}", x.category).to_lowercase(),
            });
        }
        m
    };
    let (sa, sb) = (strs(a), strs(b));
    let strings_added: Vec<StrRef> = sb
        .iter()
        .filter(|(k, _)| !sa.contains_key(*k))
        .map(|(_, v)| v.clone())
        .collect();
    let strings_removed: Vec<StrRef> = sa
        .iter()
        .filter(|(k, _)| !sb.contains_key(*k))
        .map(|(_, v)| v.clone())
        .collect();

    // Clases y métodos.
    let classes = class_changes(a.objc, b.objc);

    // Constantes y claves (etapa 9 de ANALIZAR TODO en ambos lados).
    let secrets = secret_changes(a, b);

    let summary = Summary {
        functions_a: ia.len(),
        functions_b: ib.len(),
        identical: identical.len(),
        changed: changed.len(),
        added: added.len(),
        removed: removed.len(),
        strings_added: strings_added.len(),
        strings_removed: strings_removed.len(),
        classes_added: classes.iter().filter(|c| c.status == "added").count(),
        classes_removed: classes.iter().filter(|c| c.status == "removed").count(),
        classes_changed: classes.iter().filter(|c| c.status == "changed").count(),
        secrets_changed: secrets.len(),
        similarity: (same_insns as f32 / total_insns as f32).min(1.0),
        by_method,
    };
    DiffResult {
        file_a: a.file.clone(),
        file_b: b.file.clone(),
        summary,
        changed,
        identical,
        added,
        removed,
        strings_added,
        strings_removed,
        classes,
        secrets,
        ms: t0.elapsed().as_secs_f64() * 1000.0,
    }
}

fn class_changes(a: &ObjcMetadata, b: &ObjcMetadata) -> Vec<ClassChange> {
    type Shape = (BTreeSet<String>, BTreeSet<String>);
    let shape = |o: &ObjcMetadata| -> BTreeMap<String, Shape> {
        let mut m: BTreeMap<String, Shape> = BTreeMap::new();
        for k in &o.classes {
            let e = m.entry(k.name.clone()).or_default();
            e.0.extend(k.class_methods.iter().map(|x| format!("+{}", x.name)));
            e.0.extend(k.instance_methods.iter().map(|x| format!("-{}", x.name)));
            e.1.extend(
                k.ivars
                    .iter()
                    .map(|i| format!("{} {}", i.type_encoding, i.name)),
            );
        }
        for k in &o.categories {
            let e = m.entry(k.class_name.clone()).or_default();
            e.0.extend(
                k.class_methods
                    .iter()
                    .map(|x| format!("+{} ({})", x.name, k.name)),
            );
            e.0.extend(
                k.instance_methods
                    .iter()
                    .map(|x| format!("-{} ({})", x.name, k.name)),
            );
        }
        m
    };
    let (sa, sb) = (shape(a), shape(b));
    let mut out = Vec::new();
    let names: BTreeSet<&String> = sa.keys().chain(sb.keys()).collect();
    for n in names {
        match (sa.get(n), sb.get(n)) {
            (None, Some(y)) => out.push(ClassChange {
                class: n.clone(),
                status: "added",
                methods_added: y.0.iter().cloned().collect(),
                methods_removed: vec![],
                ivars_added: y.1.iter().cloned().collect(),
                ivars_removed: vec![],
            }),
            (Some(x), None) => out.push(ClassChange {
                class: n.clone(),
                status: "removed",
                methods_added: vec![],
                methods_removed: x.0.iter().cloned().collect(),
                ivars_added: vec![],
                ivars_removed: x.1.iter().cloned().collect(),
            }),
            (Some(x), Some(y)) => {
                let c = ClassChange {
                    class: n.clone(),
                    status: "changed",
                    methods_added: y.0.difference(&x.0).cloned().collect(),
                    methods_removed: x.0.difference(&y.0).cloned().collect(),
                    ivars_added: y.1.difference(&x.1).cloned().collect(),
                    ivars_removed: x.1.difference(&y.1).cloned().collect(),
                };
                if !(c.methods_added.is_empty()
                    && c.methods_removed.is_empty()
                    && c.ivars_added.is_empty()
                    && c.ivars_removed.is_empty())
                {
                    out.push(c);
                }
            }
            (None, None) => {}
        }
    }
    out
}

fn secret_changes(a: &Side, b: &Side) -> Vec<SecretChange> {
    let collect = |s: &Side| -> BTreeMap<String, (String, String)> {
        let ctx = reva_audit::Ctx {
            img: s.img,
            objc: s.objc,
            an: s.an,
            file: s.file.clone(),
            libs: std::sync::OnceLock::new(),
        };
        let mut m = BTreeMap::new();
        let r = reva_audit::stages::run_stage(&ctx, reva_audit::Stage::Crypto);
        let st = reva_audit::stages::run_stage(&ctx, reva_audit::Stage::Strings);
        for f in r.findings.iter().chain(st.findings.iter()) {
            if !matches!(
                f.id.as_str(),
                "crypto.key"
                    | "crypto.pem"
                    | "crypto.constant"
                    | "crypto.scheme"
                    | "strings.secret"
                    | "strings.xor"
            ) {
                continue;
            }
            // Clave estable: tipo + evidencia sin direcciones (los bytes/valor).
            // Sin la ubicación ("← _main+0x80"): cambia al moverse el código.
            let ev = f
                .evidence
                .first()
                .map(|e| e.text.split(" ← ").next().unwrap_or("").to_string())
                .unwrap_or_default();
            let key = format!(
                "{}|{}",
                f.id,
                if f.id == "crypto.scheme" {
                    f.title.clone()
                } else {
                    ev.clone()
                }
            );
            m.insert(key, (f.title.clone(), ev));
        }
        m
    };
    let (ka, kb) = std::thread::scope(|sc| {
        let h = sc.spawn(|| collect(a));
        let kb = collect(b);
        (h.join().unwrap_or_default(), kb)
    });
    let mut out = Vec::new();
    for (k, (t, e)) in &kb {
        if !ka.contains_key(k) {
            out.push(SecretChange {
                status: "added",
                kind: k.split('|').next().unwrap_or("").to_string(),
                title: t.clone(),
                evidence: e.clone(),
            });
        }
    }
    for (k, (t, e)) in &ka {
        if !kb.contains_key(k) {
            out.push(SecretChange {
                status: "removed",
                kind: k.split('|').next().unwrap_or("").to_string(),
                title: t.clone(),
                evidence: e.clone(),
            });
        }
    }
    out
}

// ------------------------------------------------------------- lado a lado

#[derive(Debug, Clone, Serialize)]
pub struct SideLine {
    pub addr: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// same · changed · added · removed
    pub status: &'static str,
    pub a: Option<SideLine>,
    pub b: Option<SideLine>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SideBySide {
    pub name_a: String,
    pub name_b: String,
    pub rows: Vec<Row>,
    pub similarity: f32,
}

fn func_lines(s: &Side, f: &Function) -> Vec<(SideLine, u32)> {
    let lines = reva_analysis::listing::function_lines(s.img, s.an, f);
    let norm = if is_x86(s.img) {
        lines
            .iter()
            .map(|l| {
                x86_word(
                    &l.mnemonic,
                    &l.operands,
                    l.target.is_some() || l.comment.is_some(),
                )
            })
            .collect()
    } else {
        let words: Vec<u32> = lines.iter().map(|l| l.word).collect();
        normalize(&words)
    };
    lines
        .iter()
        .zip(norm)
        .map(|(l, n)| {
            let mut t = format!("{:<8} {}", l.mnemonic, l.operands)
                .trim_end()
                .to_string();
            if let Some(c) = &l.comment {
                t.push_str(&format!("  ; {c}"));
            }
            (
                SideLine {
                    addr: format!("{:#x}", l.addr),
                    text: t,
                },
                n,
            )
        })
        .collect()
}

/// Alinea dos funciones instrucción a instrucción (LCS sobre las normalizadas).
pub fn side_by_side(a: &Side, fa: Va, b: &Side, fb: Va) -> Option<SideBySide> {
    let f1 = a.an.function_containing(fa)?;
    let f2 = b.an.function_containing(fb)?;
    let la = func_lines(a, f1);
    let lb = func_lines(b, f2);
    let (n, m) = (la.len(), lb.len());
    let mut rows = Vec::with_capacity(n.max(m));
    let mut same = 0usize;
    if n.saturating_mul(m) <= 16_000_000 {
        // LCS clásico (tabla de u16 suficiente hasta 65k).
        let w = m + 1;
        let mut t = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                let v = if la.get(i).map(|x| x.1) == lb.get(j).map(|x| x.1) {
                    t.get((i + 1) * w + j + 1).copied().unwrap_or(0) + 1
                } else {
                    t.get((i + 1) * w + j)
                        .copied()
                        .unwrap_or(0)
                        .max(t.get(i * w + j + 1).copied().unwrap_or(0))
                };
                if let Some(c) = t.get_mut(i * w + j) {
                    *c = v;
                }
            }
        }
        let (mut i, mut j) = (0, 0);
        let mut pend_a: Vec<SideLine> = Vec::new();
        let mut pend_b: Vec<SideLine> = Vec::new();
        let flush = |rows: &mut Vec<Row>, pa: &mut Vec<SideLine>, pb: &mut Vec<SideLine>| {
            let k = pa.len().max(pb.len());
            let mut ia = pa.drain(..);
            let mut ib = pb.drain(..);
            for _ in 0..k {
                let (x, y) = (ia.next(), ib.next());
                let status = match (&x, &y) {
                    (Some(_), Some(_)) => "changed",
                    (Some(_), None) => "removed",
                    _ => "added",
                };
                rows.push(Row { status, a: x, b: y });
            }
        };
        while i < n || j < m {
            let eq = i < n && j < m && la.get(i).map(|x| x.1) == lb.get(j).map(|x| x.1);
            if eq {
                flush(&mut rows, &mut pend_a, &mut pend_b);
                rows.push(Row {
                    status: "same",
                    a: la.get(i).map(|x| x.0.clone()),
                    b: lb.get(j).map(|x| x.0.clone()),
                });
                same += 1;
                i += 1;
                j += 1;
            } else if j >= m
                || (i < n
                    && t.get((i + 1) * w + j).copied().unwrap_or(0)
                        >= t.get(i * w + j + 1).copied().unwrap_or(0))
            {
                if let Some(x) = la.get(i) {
                    pend_a.push(x.0.clone());
                }
                i += 1;
            } else {
                if let Some(x) = lb.get(j) {
                    pend_b.push(x.0.clone());
                }
                j += 1;
            }
        }
        flush(&mut rows, &mut pend_a, &mut pend_b);
    } else {
        for k in 0..n.max(m) {
            let (x, y) = (la.get(k), lb.get(k));
            let st = match (x, y) {
                (Some(p), Some(q)) if p.1 == q.1 => {
                    same += 1;
                    "same"
                }
                (Some(_), Some(_)) => "changed",
                (Some(_), None) => "removed",
                _ => "added",
            };
            rows.push(Row {
                status: st,
                a: x.map(|p| p.0.clone()),
                b: y.map(|q| q.0.clone()),
            });
        }
    }
    Some(SideBySide {
        name_a: f1.name.clone(),
        name_b: f2.name.clone(),
        similarity: 2.0 * same as f32 / (n + m).max(1) as f32,
        rows,
    })
}

/// Una función que solo existe en un lado (toda añadida o toda eliminada).
pub fn one_side(s: &Side, ea: Va, added: bool) -> Option<SideBySide> {
    let f = s.an.function_containing(ea)?;
    let rows = func_lines(s, f)
        .into_iter()
        .map(|(l, _)| {
            if added {
                Row {
                    status: "added",
                    a: None,
                    b: Some(l),
                }
            } else {
                Row {
                    status: "removed",
                    a: Some(l),
                    b: None,
                }
            }
        })
        .collect();
    let (name_a, name_b) = if added {
        (String::new(), f.name.clone())
    } else {
        (f.name.clone(), String::new())
    };
    Some(SideBySide {
        name_a,
        name_b,
        rows,
        similarity: 0.0,
    })
}

// ------------------------------------------------------------------ informe

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Informe en Markdown (`md`), HTML autocontenido (`html`), JSON (`json`) o texto (`txt`).
/// Frases del informe de diff en inglés (`--lang en`).
const DIFF_EN: &[(&str, &str)] = &[
    ("Funciones modificadas", "Changed functions"),
    ("Funciones nuevas / eliminadas", "Added / removed functions"),
    ("Funciones nuevas", "Added functions"),
    ("Funciones eliminadas", "Removed functions"),
    ("Clases y métodos", "Classes and methods"),
    (
        "Claves, constantes y secretos",
        "Keys, constants and secrets",
    ),
    ("Claves/constantes cambiadas", "Changed keys/constants"),
    ("Claves y constantes", "Keys and constants"),
    ("Strings nuevas", "Added strings"),
    ("Strings eliminadas", "Removed strings"),
    ("Parecido del código", "Code similarity"),
    ("Emparejada por", "Matched by"),
    ("Emparejado", "Matching"),
    ("Parecido", "Similarity"),
    ("parecido", "similarity"),
    ("idénticas", "identical"),
    ("Idénticas", "Identical"),
    ("modificadas", "changed"),
    ("Modificadas", "Changed"),
    ("nuevas", "added"),
    ("Nuevas", "Added"),
    ("eliminadas", "removed"),
    ("Eliminadas", "Removed"),
    ("Funciones", "Functions"),
    ("Función", "Function"),
    ("Clases", "Classes"),
    ("cambios", "changes"),
    ("<th>Por</th>", "<th>By</th>"),
    ("lang=\"es\"", "lang=\"en\""),
];

pub fn render(r: &DiffResult, format: &str) -> Result<String, String> {
    let out = render_es(r, format)?;
    Ok(if reva_core::i18n::is_en() && format != "json" {
        reva_core::i18n::replace_phrases(&out, DIFF_EN)
    } else {
        out
    })
}

fn render_es(r: &DiffResult, format: &str) -> Result<String, String> {
    let s = &r.summary;
    let head = format!(
        "{} → {}\nFunciones: {} → {} · idénticas {} · modificadas {} · nuevas {} · eliminadas {} · parecido {:.1}%\nStrings: +{} −{} · Clases: +{} −{} ~{} · Claves/constantes cambiadas: {} · {:.0} ms",
        r.file_a, r.file_b, s.functions_a, s.functions_b, s.identical, s.changed, s.added, s.removed, s.similarity * 100.0, s.strings_added, s.strings_removed, s.classes_added, s.classes_removed, s.classes_changed, s.secrets_changed, r.ms
    );
    match format {
        "json" => serde_json::to_string_pretty(r).map_err(|e| e.to_string()),
        "txt" => {
            let mut o = format!("DIFF {head}\n\nEmparejado: {:?}\n", s.by_method);
            o.push_str("\n== Funciones modificadas ==\n");
            for p in &r.changed {
                o.push_str(&format!(
                    "  {:>5.1}%  {:#x} → {:#x}  {}{}  [{}]\n",
                    p.similarity * 100.0,
                    p.a.addr,
                    p.b.addr,
                    p.a.name,
                    if p.a.name != p.b.name {
                        format!(" → {}", p.b.name)
                    } else {
                        String::new()
                    },
                    p.how
                ));
            }
            o.push_str("\n== Funciones nuevas ==\n");
            for f in &r.added {
                o.push_str(&format!("  + {:#x} {} ({} B)\n", f.addr, f.name, f.size));
            }
            o.push_str("\n== Funciones eliminadas ==\n");
            for f in &r.removed {
                o.push_str(&format!("  - {:#x} {} ({} B)\n", f.addr, f.name, f.size));
            }
            o.push_str("\n== Clases ==\n");
            for c in &r.classes {
                o.push_str(&format!(
                    "  [{}] {}  +{:?} −{:?}\n",
                    c.status, c.class, c.methods_added, c.methods_removed
                ));
            }
            o.push_str("\n== Claves, constantes y secretos ==\n");
            for x in &r.secrets {
                o.push_str(&format!("  [{}] {} — {}\n", x.status, x.title, x.evidence));
            }
            o.push_str("\n== Strings nuevas ==\n");
            for x in &r.strings_added {
                o.push_str(&format!("  + {:?}\n", x.value));
            }
            o.push_str("\n== Strings eliminadas ==\n");
            for x in &r.strings_removed {
                o.push_str(&format!("  - {:?}\n", x.value));
            }
            Ok(o)
        }
        "md" => {
            let mut o = format!("# Diff · {} → {}\n\n", r.file_a, r.file_b);
            o.push_str(&format!("| | |\n|---|---|\n| Funciones | {} → {} |\n| Idénticas | {} |\n| Modificadas | {} |\n| Nuevas | {} |\n| Eliminadas | {} |\n| Parecido del código | {:.1}% |\n| Strings | +{} / −{} |\n| Clases | +{} / −{} / ~{} |\n| Claves y constantes | {} cambios |\n\n", s.functions_a, s.functions_b, s.identical, s.changed, s.added, s.removed, s.similarity * 100.0, s.strings_added, s.strings_removed, s.classes_added, s.classes_removed, s.classes_changed, s.secrets_changed));
            o.push_str("## Funciones modificadas\n\n| Parecido | A | B | Función | Emparejada por |\n|---:|---|---|---|---|\n");
            for p in &r.changed {
                o.push_str(&format!(
                    "| {:.1}% | `{:#x}` | `{:#x}` | {} | {} |\n",
                    p.similarity * 100.0,
                    p.a.addr,
                    p.b.addr,
                    p.a.name.replace('|', "\\|"),
                    p.how
                ));
            }
            o.push_str("\n## Funciones nuevas\n\n");
            for f in &r.added {
                o.push_str(&format!("- `{:#x}` {} ({} B)\n", f.addr, f.name, f.size));
            }
            o.push_str("\n## Funciones eliminadas\n\n");
            for f in &r.removed {
                o.push_str(&format!("- `{:#x}` {} ({} B)\n", f.addr, f.name, f.size));
            }
            o.push_str("\n## Clases y métodos\n\n");
            for c in &r.classes {
                o.push_str(&format!(
                    "- **{}** ({}): +{} −{}\n",
                    c.class,
                    c.status,
                    c.methods_added.join(", "),
                    c.methods_removed.join(", ")
                ));
            }
            o.push_str("\n## Claves, constantes y secretos\n\n");
            for x in &r.secrets {
                o.push_str(&format!(
                    "- [{}] {} — `{}`\n",
                    x.status,
                    x.title,
                    x.evidence.replace('`', "'")
                ));
            }
            o.push_str("\n## Strings\n\n");
            for x in &r.strings_added {
                o.push_str(&format!("- \\+ `{}`\n", x.value.replace('`', "'")));
            }
            for x in &r.strings_removed {
                o.push_str(&format!("- − `{}`\n", x.value.replace('`', "'")));
            }
            Ok(o)
        }
        "html" => {
            let mut o = format!("<!DOCTYPE html><html lang=\"es\"><head><meta charset=\"utf-8\"><title>Diff {} → {}</title><style>body{{background:#0f1115;color:#d6dbe4;font:14px -apple-system,Segoe UI,sans-serif;max-width:1100px;margin:auto;padding:24px}}code,td.m{{font:12.5px ui-monospace,Consolas,monospace}}table{{border-collapse:collapse;width:100%;margin:8px 0}}td,th{{border:1px solid #252b37;padding:3px 8px;text-align:left}}th{{background:#161a22}}.a{{color:#7fd18b}}.r{{color:#ff8080}}.c{{color:#f0c060}}h2{{border-bottom:1px solid #252b37;padding-bottom:4px;margin-top:28px}}</style></head><body>", esc(&r.file_a), esc(&r.file_b));
            o.push_str(&format!(
                "<h1>Diff · {} → {}</h1><pre>{}</pre>",
                esc(&r.file_a),
                esc(&r.file_b),
                esc(&head)
            ));
            o.push_str("<h2>Funciones modificadas</h2><table><tr><th>Parecido</th><th>A</th><th>B</th><th>Función</th><th>Por</th></tr>");
            for p in &r.changed {
                o.push_str(&format!("<tr><td class=c>{:.1}%</td><td class=m>{:#x}</td><td class=m>{:#x}</td><td class=m>{}</td><td>{}</td></tr>", p.similarity * 100.0, p.a.addr, p.b.addr, esc(&p.a.name), p.how));
            }
            o.push_str("</table><h2>Funciones nuevas / eliminadas</h2><table>");
            for f in &r.added {
                o.push_str(&format!("<tr><td class=a>+</td><td class=m>{:#x}</td><td class=m>{}</td><td>{} B</td></tr>", f.addr, esc(&f.name), f.size));
            }
            for f in &r.removed {
                o.push_str(&format!("<tr><td class=r>−</td><td class=m>{:#x}</td><td class=m>{}</td><td>{} B</td></tr>", f.addr, esc(&f.name), f.size));
            }
            o.push_str("</table><h2>Clases</h2><table>");
            for c in &r.classes {
                o.push_str(&format!(
                    "<tr><td>{}</td><td class=m>{}</td><td class=a>{}</td><td class=r>{}</td></tr>",
                    c.status,
                    esc(&c.class),
                    esc(&c.methods_added.join(", ")),
                    esc(&c.methods_removed.join(", "))
                ));
            }
            o.push_str("</table><h2>Claves, constantes y secretos</h2><table>");
            for x in &r.secrets {
                o.push_str(&format!(
                    "<tr><td class={}>{}</td><td>{}</td><td class=m>{}</td></tr>",
                    if x.status == "added" { "a" } else { "r" },
                    x.status,
                    esc(&x.title),
                    esc(&x.evidence)
                ));
            }
            o.push_str("</table><h2>Strings</h2><table>");
            for x in &r.strings_added {
                o.push_str(&format!(
                    "<tr><td class=a>+</td><td class=m>{}</td></tr>",
                    esc(&x.value)
                ));
            }
            for x in &r.strings_removed {
                o.push_str(&format!(
                    "<tr><td class=r>−</td><td class=m>{}</td></tr>",
                    esc(&x.value)
                ));
            }
            o.push_str("</table></body></html>\n");
            Ok(o)
        }
        other => Err(format!(
            "formato desconocido: {other} (md, html, json, txt)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_ignores_relocation() {
        // bl +0x100 vs bl +0x2000; adrp x8 / add x8, x8, #0x10 vs #0x80; cbz w0 distinto destino
        let a = [
            0x9400_0040,
            0x9000_0008,
            0x9100_4108,
            0x3400_0060,
            0xd65f_03c0,
        ];
        let b = [
            0x9400_0800,
            0xb000_0108,
            0x9102_0108,
            0x3400_0200,
            0xd65f_03c0,
        ];
        assert_eq!(normalize(&a), normalize(&b));
        // Pero un cambio de lógica sí se nota (add x8 con otro registro fuente).
        let c = [
            0x9400_0040,
            0x9000_0008,
            0x9100_4128,
            0x3400_0060,
            0xd65f_03c0,
        ];
        assert_ne!(normalize(&a), normalize(&c));
        // mov w0, #1 vs mov w0, #2: constantes distintas = cambio.
        assert_ne!(normalize(&[0x5280_0020]), normalize(&[0x5280_0040]));
    }
}
