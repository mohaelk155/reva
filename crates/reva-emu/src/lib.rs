//! Emulador ARM64 (enteros) en Rust puro: ejecuta una función del binario con los
//! argumentos que tú elijas y devuelve el resultado, la memoria escrita (con las
//! strings que aparezcan, p. ej. una URL descifrada) y la traza.
//!
//! - Memoria: las secciones del binario se cargan bajo demanda (copy-on-write) con
//!   los punteros de los fixups ya resueltos; pila de 1 MiB; montículo para
//!   argumentos y `malloc`.
//! - Imports: `strlen`, `memcpy`, `memset`, `malloc`, `strcmp`… emulados; el resto
//!   devuelve 0 y queda anotado. Las llamadas a funciones propias se siguen.
//! - PAC: las instrucciones de autenticación se tratan como NOP (los punteros del
//!   binario ya están resueltos sin firma).
//! - SIMD: solo lo necesario para prólogos/copias (LDP/STP/LDR/STR de registros
//!   V, `movi #0`, `fmov` entre X y D). Lo demás para la emulación con un error claro.

use reva_analysis::Analysis;
use reva_core::Va;
use reva_macho::{MachO, Ptr};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

const PAGE: u64 = 4096;
const STACK_TOP: u64 = 0x7fff_f000_0000;
const STACK_SIZE: u64 = 1 << 20;
const HEAP_BASE: u64 = 0x6000_0000_0000;
const HEAP_SIZE: u64 = 64 << 20;
/// Zona de "direcciones de imports": cada import tiene 16 bytes legibles a cero.
const IMPORT_BASE: u64 = 0x5000_0000_0000;
const IMPORT_SIZE: u64 = 1 << 24;
/// Dirección de retorno final: al saltar aquí termina la emulación.
const SENTINEL: u64 = 0x0dea_d000_0000;

/// Argumento de entrada.
#[derive(Debug, Clone)]
pub enum Arg {
    Int(u64),
    /// Bytes copiados al montículo; se pasa el puntero.
    Bytes(Vec<u8>),
    /// Búfer de N bytes a cero en el montículo; se pasa el puntero.
    Buffer(u64),
}

impl Arg {
    /// `123`, `0x10`, `"texto"`, `hex:de ad be ef`, `buf:256`, `@0x100004000` (dirección tal cual).
    pub fn parse(s: &str) -> Result<Arg, String> {
        let t = s.trim();
        if let Some(q) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            let mut b = q.replace("\\n", "\n").replace("\\0", "\0").into_bytes();
            b.push(0);
            return Ok(Arg::Bytes(b));
        }
        if let Some(h) = t.strip_prefix("hex:") {
            let b: Result<Vec<u8>, _> = h
                .split_whitespace()
                .map(|x| u8::from_str_radix(x, 16))
                .collect();
            return b
                .map(Arg::Bytes)
                .map_err(|_| format!("bytes inválidos: {h}"));
        }
        if let Some(n) = t.strip_prefix("buf:") {
            return parse_u64(n)
                .map(Arg::Buffer)
                .ok_or_else(|| format!("tamaño inválido: {n}"));
        }
        let t = t.strip_prefix('@').unwrap_or(t);
        if let Some(neg) = t.strip_prefix('-') {
            return parse_u64(neg)
                .map(|v| Arg::Int(v.wrapping_neg()))
                .ok_or_else(|| format!("número inválido: {s}"));
        }
        parse_u64(t).map(Arg::Int).ok_or_else(|| {
            format!("argumento inválido: {s} (usa 123, 0x10, \"texto\", hex:.., buf:N)")
        })
    }
}

fn parse_u64(s: &str) -> Option<u64> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Write {
    pub addr: String,
    pub len: u64,
    pub hex: String,
    /// Texto legible si lo hay.
    pub text: Option<String>,
    /// stack · heap · image
    pub region: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct CallLog {
    pub at: String,
    pub name: String,
    pub x0: String,
    pub x1: String,
    pub x2: String,
    pub ret: String,
    pub emulated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EmuResult {
    pub ok: bool,
    /// Por qué terminó.
    pub stop: String,
    pub x0: String,
    pub x0_dec: i64,
    /// Si x0 apunta a una string legible.
    pub x0_string: Option<String>,
    pub steps: u64,
    pub registers: Vec<(String, String)>,
    /// Punteros que se pasaron como argumentos (para ver los búferes).
    pub args: Vec<String>,
    pub writes: Vec<Write>,
    /// Strings legibles en la memoria escrita (lo más útil para descifrados).
    pub strings: Vec<(String, String)>,
    pub calls: Vec<CallLog>,
    /// Últimas instrucciones ejecutadas.
    pub trace: Vec<String>,
    pub ms: f64,
}

struct Mem<'m, 'a> {
    img: &'m MachO<'a>,
    pages: HashMap<u64, Box<[u8]>>,
    dirty: BTreeMap<u64, u64>,
    fixups: HashMap<Va, u64>,
    imports: Vec<String>,
    import_idx: HashMap<String, u64>,
    heap_next: u64,
}

impl<'m, 'a> Mem<'m, 'a> {
    fn new(img: &'m MachO<'a>) -> Self {
        let mut m = Mem {
            img,
            pages: HashMap::new(),
            dirty: BTreeMap::new(),
            fixups: HashMap::new(),
            imports: Vec::new(),
            import_idx: HashMap::new(),
            heap_next: HEAP_BASE + 0x1000,
        };
        let locs: Vec<Va> = match &img.chained {
            Some(ch) => ch.fixups.iter().map(|f| f.location).collect(),
            None => img.binds.iter().map(|b| b.location).collect(),
        };
        for loc in locs {
            let v = match img.ptr(loc) {
                Ptr::Addr { va, .. } => va,
                Ptr::Import { name, .. } => m.import_addr(&name),
                _ => 0,
            };
            m.fixups.insert(loc, v);
        }
        m
    }

    fn import_addr(&mut self, name: &str) -> u64 {
        if let Some(&i) = self.import_idx.get(name) {
            return IMPORT_BASE + i * 16;
        }
        let i = self.imports.len() as u64;
        self.imports.push(name.to_string());
        self.import_idx.insert(name.to_string(), i);
        IMPORT_BASE + i * 16
    }

    fn import_name(&self, addr: u64) -> Option<&str> {
        if !(IMPORT_BASE..IMPORT_BASE + IMPORT_SIZE).contains(&addr) {
            return None;
        }
        self.imports
            .get(((addr - IMPORT_BASE) / 16) as usize)
            .map(String::as_str)
    }

    fn page(&mut self, base: u64) -> Result<&mut Box<[u8]>, String> {
        if !self.pages.contains_key(&base) {
            let mapped = (STACK_TOP - STACK_SIZE..STACK_TOP).contains(&base)
                || (HEAP_BASE..HEAP_BASE + HEAP_SIZE).contains(&base)
                || (IMPORT_BASE..IMPORT_BASE + IMPORT_SIZE).contains(&base);
            let mut p = vec![0u8; PAGE as usize].into_boxed_slice();
            if !mapped {
                let mut any = false;
                for seg in self
                    .img
                    .segments
                    .iter()
                    .filter(|s| s.segname != "__PAGEZERO" && s.vmsize > 0)
                {
                    let (lo, hi) = (
                        seg.vmaddr.max(base),
                        (seg.vmaddr + seg.vmsize).min(base + PAGE),
                    );
                    if lo >= hi {
                        continue;
                    }
                    any = true;
                    let n = self.img.readable_len(lo, hi - lo);
                    if let Some(b) = self.img.read_bytes(lo, n) {
                        if let Some(dst) =
                            p.get_mut((lo - base) as usize..(lo - base + b.len() as u64) as usize)
                        {
                            dst.copy_from_slice(b);
                        }
                    }
                }
                if !any {
                    return Err(format!("acceso a memoria no mapeada {base:#x}"));
                }
                for (&loc, &v) in self
                    .fixups
                    .iter()
                    .filter(|(l, _)| **l >= base && **l + 8 <= base + PAGE)
                {
                    if let Some(dst) = p.get_mut((loc - base) as usize..(loc - base + 8) as usize) {
                        dst.copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
            self.pages.insert(base, p);
        }
        self.pages
            .get_mut(&base)
            .ok_or_else(|| "página".to_string())
    }

    fn read(&mut self, addr: u64, out: &mut [u8]) -> Result<(), String> {
        let mut i = 0usize;
        while i < out.len() {
            let a = addr.wrapping_add(i as u64);
            let base = a & !(PAGE - 1);
            let off = (a - base) as usize;
            let n = (PAGE as usize - off).min(out.len() - i);
            let p = self.page(base)?;
            let src = p.get(off..off + n).ok_or("lectura")?;
            out.get_mut(i..i + n).ok_or("lectura")?.copy_from_slice(src);
            i += n;
        }
        Ok(())
    }

    fn write(&mut self, addr: u64, data: &[u8]) -> Result<(), String> {
        if (IMPORT_BASE..IMPORT_BASE + IMPORT_SIZE).contains(&addr) {
            return Ok(()); // escrituras en variables importadas: se ignoran
        }
        let mut i = 0usize;
        while i < data.len() {
            let a = addr.wrapping_add(i as u64);
            let base = a & !(PAGE - 1);
            let off = (a - base) as usize;
            let n = (PAGE as usize - off).min(data.len() - i);
            let p = self.page(base)?;
            p.get_mut(off..off + n)
                .ok_or("escritura")?
                .copy_from_slice(data.get(i..i + n).ok_or("escritura")?);
            i += n;
        }
        if !data.is_empty() {
            let (s, e) = (addr, addr + data.len() as u64);
            // Fusiona con rangos adyacentes.
            let mut start = s;
            let mut end = e;
            let over: Vec<(u64, u64)> = self
                .dirty
                .range(..=e)
                .filter(|(&a, &b)| b >= s && a <= e)
                .map(|(&a, &b)| (a, b))
                .collect();
            for (a, b) in over {
                start = start.min(a);
                end = end.max(b);
                self.dirty.remove(&a);
            }
            self.dirty.insert(start, end);
        }
        Ok(())
    }

    fn r64(&mut self, a: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.read(a, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    fn rn(&mut self, a: u64, n: usize) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.read(a, b.get_mut(..n).ok_or("tamaño")?)?;
        Ok(u64::from_le_bytes(b))
    }

    fn wn(&mut self, a: u64, v: u64, n: usize) -> Result<(), String> {
        let b = v.to_le_bytes();
        self.write(a, b.get(..n).ok_or("tamaño")?)
    }

    fn cstr(&mut self, a: u64, max: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        for i in 0..max as u64 {
            let mut b = [0u8; 1];
            self.read(a + i, &mut b)?;
            if b[0] == 0 {
                break;
            }
            out.push(b[0]);
        }
        Ok(out)
    }

    fn alloc(&mut self, n: u64) -> Result<u64, String> {
        let p = (self.heap_next + 15) & !15;
        if p + n > HEAP_BASE + HEAP_SIZE {
            return Err("montículo agotado".into());
        }
        self.heap_next = p + n.max(1);
        Ok(p)
    }
}

/// Opciones.
#[derive(Debug, Clone)]
pub struct Options {
    pub max_steps: u64,
    pub trace_len: usize,
    /// Seguir llamadas a funciones propias (si no, se saltan devolviendo 0).
    pub follow_calls: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_steps: 2_000_000,
            trace_len: 64,
            follow_calls: true,
        }
    }
}

struct Cpu {
    x: [u64; 31],
    sp: u64,
    pc: u64,
    n: bool,
    z: bool,
    c: bool,
    v: bool,
    vreg: [u128; 32],
}

impl Cpu {
    fn r(&self, n: u32) -> u64 {
        self.x.get(n as usize).copied().unwrap_or(0) // 31 = xzr
    }
    fn r_sp(&self, n: u32) -> u64 {
        if n == 31 {
            self.sp
        } else {
            self.r(n)
        }
    }
    fn w(&mut self, n: u32, v: u64, sf: bool) {
        let v = if sf { v } else { v & 0xffff_ffff };
        if let Some(r) = self.x.get_mut(n as usize) {
            *r = v;
        }
    }
    fn w_sp(&mut self, n: u32, v: u64, sf: bool) {
        if n == 31 {
            self.sp = if sf { v } else { v & 0xffff_ffff };
        } else {
            self.w(n, v, sf);
        }
    }
    fn cond(&self, c: u32) -> bool {
        let r = match c >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => true,
        };
        if c & 1 == 1 && c != 0xf {
            !r
        } else {
            r
        }
    }
    fn set_nzcv(&mut self, f: u32) {
        self.n = f & 8 != 0;
        self.z = f & 4 != 0;
        self.c = f & 2 != 0;
        self.v = f & 1 != 0;
    }
}

fn add_with_carry(x: u64, y: u64, carry: bool, sf: bool) -> (u64, u32) {
    if sf {
        let (r1, c1) = x.overflowing_add(y);
        let (r, c2) = r1.overflowing_add(u64::from(carry));
        let v = ((x ^ r) & (y ^ r)) >> 63 == 1;
        let n = r >> 63 == 1;
        (
            r,
            (u32::from(n) << 3)
                | (u32::from(r == 0) << 2)
                | (u32::from(c1 || c2) << 1)
                | u32::from(v),
        )
    } else {
        let (x, y) = (x & 0xffff_ffff, y & 0xffff_ffff);
        let full = x + y + u64::from(carry);
        let r = full & 0xffff_ffff;
        let v = ((x ^ r) & (y ^ r)) >> 31 & 1 == 1;
        let n = r >> 31 == 1;
        (
            r,
            (u32::from(n) << 3)
                | (u32::from(r == 0) << 2)
                | (u32::from(full >> 32 != 0) << 1)
                | u32::from(v),
        )
    }
}

fn shift(v: u64, typ: u32, amt: u32, sf: bool) -> u64 {
    let bits = if sf { 64 } else { 32 };
    let amt = amt % bits;
    let mask = if sf { u64::MAX } else { 0xffff_ffff };
    let v = v & mask;
    (match typ {
        0 => v.checked_shl(amt).unwrap_or(0),
        1 => v.checked_shr(amt).unwrap_or(0),
        2 => {
            if sf {
                ((v as i64) >> amt) as u64
            } else {
                (((v as u32) as i32) >> amt) as u32 as u64
            }
        }
        _ => {
            if sf {
                v.rotate_right(amt)
            } else {
                (v as u32).rotate_right(amt) as u64
            }
        }
    }) & mask
}

fn extend(v: u64, opt: u32, amt: u32) -> u64 {
    let x = match opt {
        0 => v & 0xff,
        1 => v & 0xffff,
        2 => v & 0xffff_ffff,
        3 => v,
        4 => (v as u8 as i8) as i64 as u64,
        5 => (v as u16 as i16) as i64 as u64,
        6 => (v as u32 as i32) as i64 as u64,
        _ => v,
    };
    x << amt
}

/// DecodeBitMasks del manual de ARM.
fn bitmask(n: u32, imms: u32, immr: u32, sf: bool) -> Option<u64> {
    let len = 31 - ((n << 6) | (!imms & 0x3f)).leading_zeros();
    if !(1..=6).contains(&len) {
        return None;
    }
    let esize = 1u32 << len;
    let levels = esize - 1;
    let s = imms & levels;
    let r = immr & levels;
    if s == levels {
        return None;
    }
    let welem: u64 = if s + 1 >= 64 {
        u64::MAX
    } else {
        (1u64 << (s + 1)) - 1
    };
    let emask = if esize == 64 {
        u64::MAX
    } else {
        (1u64 << esize) - 1
    };
    let rot = if r == 0 {
        welem
    } else {
        ((welem >> r) | (welem << (esize - r))) & emask
    };
    let mut out = 0u64;
    let mut i = 0;
    while i < 64 {
        out |= rot << i;
        i += esize;
    }
    Some(if sf { out } else { out & 0xffff_ffff })
}

fn hexs(v: u64) -> String {
    format!("{v:#x}")
}

fn printable(b: &[u8]) -> Option<String> {
    let t: &[u8] = match b.iter().position(|&c| c == 0) {
        Some(i) => b.get(..i).unwrap_or(b),
        None => b,
    };
    if t.len() >= 4
        && t.iter()
            .all(|&c| (0x20..0x7f).contains(&c) || c == b'\n' || c == b'\t')
    {
        Some(String::from_utf8_lossy(t).into_owned())
    } else {
        None
    }
}

struct Machine<'m, 'a> {
    m: Mem<'m, 'a>,
    cpu: Cpu,
    an: &'m Analysis,
    stubs: HashMap<Va, String>,
    local_stubs: HashMap<Va, Va>,
    trace: std::collections::VecDeque<String>,
    calls: Vec<CallLog>,
    steps: u64,
    depth: i32,
    arg_ptrs: Vec<String>,
}

impl<'m, 'a> Machine<'m, 'a> {
    fn new(img: &'m MachO<'a>, an: &'m Analysis, entry: Va) -> Self {
        Machine {
            m: Mem::new(img),
            cpu: Cpu {
                x: [0; 31],
                sp: STACK_TOP - 0x1000,
                pc: entry,
                n: false,
                z: false,
                c: false,
                v: false,
                vreg: [0; 32],
            },
            an,
            stubs: an
                .stubs
                .iter()
                .filter(|s| s.got.and_then(|g| img.ptr(g).addr()).is_none())
                .map(|s| (s.address, s.name.clone()))
                .collect(),
            // PLT de ELF hacia funciones propias: la llamada va directa al destino.
            local_stubs: an
                .stubs
                .iter()
                .filter_map(|s| Some((s.address, s.got.and_then(|g| img.ptr(g).addr())?)))
                .collect(),
            trace: std::collections::VecDeque::new(),
            calls: Vec::new(),
            steps: 0,
            depth: 0,
            arg_ptrs: Vec::new(),
        }
    }

    fn set_args(&mut self, args: &[Arg]) -> Result<(), String> {
        for (i, a) in args.iter().take(8).enumerate() {
            let v = match a {
                Arg::Int(v) => *v,
                Arg::Bytes(b) => {
                    let p = self.m.alloc(b.len() as u64 + 16)?;
                    self.m.write(p, b)?;
                    self.arg_ptrs
                        .push(format!("x{i} = {p:#x} ({} bytes)", b.len()));
                    p
                }
                Arg::Buffer(n) => {
                    let p = self.m.alloc(*n)?;
                    self.arg_ptrs
                        .push(format!("x{i} = {p:#x} (búfer de {n} bytes)"));
                    p
                }
            };
            self.cpu.w(i as u32, v, true);
        }
        Ok(())
    }

    /// Ejecuta hasta volver al centinela, llegar a `until` o parar.
    fn run(&mut self, until: Option<u64>, opt: &Options) -> Result<String, String> {
        loop {
            if self.cpu.pc == SENTINEL {
                return Ok("ret".into());
            }
            if Some(self.cpu.pc) == until {
                return Ok("parada".into());
            }
            if self.steps >= opt.max_steps {
                return Err(format!("límite de {} instrucciones", opt.max_steps));
            }
            let imp = self
                .stubs
                .get(&self.cpu.pc)
                .cloned()
                .or_else(|| self.m.import_name(self.cpu.pc).map(str::to_string));
            if let Some(name) = imp {
                let (ret, emulated) = hle(&name, &mut self.cpu, &mut self.m)?;
                let c = &self.cpu;
                self.calls.push(CallLog {
                    at: hexs(c.x[30].wrapping_sub(4)),
                    name: name.clone(),
                    x0: hexs(c.x[0]),
                    x1: hexs(c.x[1]),
                    x2: hexs(c.x[2]),
                    ret: hexs(ret),
                    emulated,
                });
                if self.calls.len() > 2000 {
                    self.calls.remove(0);
                }
                if name.contains("stack_chk_fail") || name == "_abort" || name == "_exit" {
                    return Err(format!("llamada a {name}"));
                }
                self.cpu.w(0, ret, true);
                self.cpu.pc = self.cpu.x[30];
                self.depth -= 1;
                continue;
            }
            let pc = self.cpu.pc;
            let mut wb = [0u8; 4];
            self.m
                .read(pc, &mut wb)
                .map_err(|e| format!("{e} (pc {pc:#x})"))?;
            let w = u32::from_le_bytes(wb);
            self.steps += 1;
            if opt.trace_len > 0 {
                let (mn, ops) = reva_arch_render(pc, w);
                self.trace.push_back(format!("{pc:#x}  {mn} {ops}"));
                if self.trace.len() > opt.trace_len {
                    self.trace.pop_front();
                }
            }
            let mut next = pc + 4;
            match step(&mut self.cpu, &mut self.m, w, pc, &mut next)? {
                Flow::Next => {}
                Flow::Call(t) => {
                    let t = self.local_stubs.get(&t).copied().unwrap_or(t);
                    let local = self.an.function(t).is_some() && !self.stubs.contains_key(&t);
                    if !opt.follow_calls && local {
                        let c = &self.cpu;
                        self.calls.push(CallLog {
                            at: hexs(pc),
                            name: self.an.describe(t),
                            x0: hexs(c.x[0]),
                            x1: hexs(c.x[1]),
                            x2: hexs(c.x[2]),
                            ret: "0x0".into(),
                            emulated: false,
                        });
                        self.cpu.w(0, 0, true);
                    } else {
                        self.cpu.x[30] = pc + 4;
                        next = t;
                        self.depth += 1;
                        if self.depth > 512 {
                            return Err("demasiada recursión".into());
                        }
                    }
                }
                Flow::Ret => self.depth -= 1,
                Flow::Stop(why) => return Ok(why),
            }
            self.cpu.pc = next;
        }
    }

    fn finish(mut self, res: Result<String, String>, t0: std::time::Instant) -> EmuResult {
        let (ok, stop) = match res {
            Ok(s) => (true, s),
            Err(e) => (false, e),
        };
        let m = &mut self.m;
        let ranges: Vec<(u64, u64)> = m.dirty.iter().map(|(&a, &b)| (a, b)).collect();
        let mut writes = Vec::new();
        let mut strings = Vec::new();
        for (a, b) in ranges.iter().copied().take(200) {
            let len = (b - a).min(4096);
            let mut buf = vec![0u8; len as usize];
            if m.read(a, &mut buf).is_err() {
                continue;
            }
            let region = if (STACK_TOP - STACK_SIZE..STACK_TOP).contains(&a) {
                "stack"
            } else if (HEAP_BASE..HEAP_BASE + HEAP_SIZE).contains(&a) {
                "heap"
            } else {
                "image"
            };
            let mut cur = Vec::new();
            let mut cur_at = a;
            for (i, &c) in buf.iter().enumerate() {
                if (0x20..0x7f).contains(&c) {
                    if cur.is_empty() {
                        cur_at = a + i as u64;
                    }
                    cur.push(c);
                } else {
                    if cur.len() >= 4 {
                        strings.push((hexs(cur_at), String::from_utf8_lossy(&cur).into_owned()));
                    }
                    cur.clear();
                }
            }
            if cur.len() >= 4 {
                strings.push((hexs(cur_at), String::from_utf8_lossy(&cur).into_owned()));
            }
            writes.push(Write {
                addr: hexs(a),
                len: b - a,
                hex: buf
                    .iter()
                    .take(64)
                    .map(|x| format!("{x:02x}"))
                    .collect::<Vec<_>>()
                    .join(" "),
                text: printable(&buf),
                region,
            });
        }
        let cpu = &self.cpu;
        let x0 = cpu.x[0];
        let x0_string = m.cstr(x0, 512).ok().and_then(|b| printable(&b));
        let mut registers: Vec<(String, String)> = cpu
            .x
            .iter()
            .enumerate()
            .map(|(i, v)| (format!("x{i}"), hexs(*v)))
            .collect();
        registers.push(("sp".into(), hexs(cpu.sp)));
        registers.push((
            "nzcv".into(),
            format!(
                "{}{}{}{}",
                if cpu.n { 'N' } else { '-' },
                if cpu.z { 'Z' } else { '-' },
                if cpu.c { 'C' } else { '-' },
                if cpu.v { 'V' } else { '-' }
            ),
        ));
        EmuResult {
            ok,
            stop,
            x0: hexs(x0),
            x0_dec: x0 as i64,
            x0_string,
            steps: self.steps,
            registers,
            args: self.arg_ptrs,
            writes,
            strings,
            calls: self.calls,
            trace: self.trace.into_iter().collect(),
            ms: t0.elapsed().as_secs_f64() * 1000.0,
        }
    }
}

/// Emula `entry` con los argumentos dados (x0..x7).
impl EmuResult {
    fn unsupported(img: &MachO, t0: std::time::Instant) -> Self {
        EmuResult {
            ok: false,
            stop: format!(
                "el emulador solo soporta arm64 (este binario es {})",
                img.arch()
            ),
            x0: "0x0".into(),
            x0_dec: 0,
            x0_string: None,
            steps: 0,
            registers: vec![],
            args: vec![],
            writes: vec![],
            strings: vec![],
            calls: vec![],
            trace: vec![],
            ms: t0.elapsed().as_secs_f64() * 1000.0,
        }
    }
}

pub fn emulate(img: &MachO, an: &Analysis, entry: Va, args: &[Arg], opt: &Options) -> EmuResult {
    let t0 = std::time::Instant::now();
    if !matches!(img.arch(), reva_core::Arch::Arm64 | reva_core::Arch::Arm64e) {
        return EmuResult::unsupported(img, t0);
    }
    let mut mc = Machine::new(img, an, entry);
    let setup = mc.set_args(args);
    mc.m.dirty.clear(); // la preparación no cuenta como "escrito por la función"
    mc.cpu.x[30] = SENTINEL;
    let res = match setup {
        Ok(()) => mc.run(None, opt),
        Err(e) => Err(e),
    };
    mc.finish(res, t0)
}

/// Emula **la llamada de un sitio concreto** con los argumentos que tendría de
/// verdad: ejecuta la función que llama desde su inicio hasta ese punto (sin
/// entrar en otras llamadas) y luego la llamada completa. Así una rutina de
/// descifrado recibe su búfer en pila, su clave y sus datos reales.
pub fn emulate_call_site(img: &MachO, an: &Analysis, site: Va, opt: &Options) -> Option<EmuResult> {
    let t0 = std::time::Instant::now();
    if !matches!(img.arch(), reva_core::Arch::Arm64 | reva_core::Arch::Arm64e) {
        return Some(EmuResult::unsupported(img, t0));
    }
    let caller = an.function_containing(site)?;
    let mut mc = Machine::new(img, an, caller.start);
    let prep = [
        Arg::Buffer(4096),
        Arg::Buffer(4096),
        Arg::Buffer(4096),
        Arg::Buffer(4096),
    ];
    if mc.set_args(&prep).is_err() {
        return None;
    }
    mc.arg_ptrs.clear();
    mc.cpu.x[30] = SENTINEL;
    let pre = Options {
        follow_calls: false,
        trace_len: 0,
        ..opt.clone()
    };
    match mc.run(Some(site), &pre) {
        Ok(s) if s == "parada" => {}
        _ => return None,
    }
    mc.m.dirty.clear();
    mc.calls.clear();
    mc.steps = 0;
    let shown: Vec<String> = mc
        .cpu
        .x
        .iter()
        .take(8)
        .enumerate()
        .map(|(i, v)| format!("x{i} = {v:#x}"))
        .collect();
    mc.arg_ptrs.extend(shown);
    let res = mc.run(Some(site + 4), opt);
    let res = match res {
        Ok(s) if s == "parada" => Ok("ret".to_string()),
        other => other,
    };
    Some(mc.finish(res, t0))
}

fn reva_arch_render(pc: u64, w: u32) -> (String, String) {
    reva_arch::arm64::render(pc, w)
}

/// Imports emulados. Devuelve (x0, emulado).
fn hle(name: &str, cpu: &mut Cpu, m: &mut Mem) -> Result<(u64, bool), String> {
    let n = name.trim_start_matches('_');
    let (a0, a1, a2) = (cpu.x[0], cpu.x[1], cpu.x[2]);
    Ok(match n {
        "strlen" => (m.cstr(a0, 1 << 20)?.len() as u64, true),
        "memcpy" | "memmove" | "__memcpy_chk" | "__memmove_chk" => {
            let mut b = vec![0u8; a2.min(16 << 20) as usize];
            m.read(a1, &mut b)?;
            m.write(a0, &b)?;
            (a0, true)
        }
        "memset" | "__memset_chk" => {
            m.write(a0, &vec![a1 as u8; a2.min(16 << 20) as usize])?;
            (a0, true)
        }
        "bzero" => {
            m.write(a0, &vec![0u8; a1.min(16 << 20) as usize])?;
            (0, true)
        }
        "malloc" => (m.alloc(a0)?, true),
        "calloc" => {
            let n = a0.saturating_mul(a1);
            let p = m.alloc(n)?;
            m.write(p, &vec![0u8; n.min(16 << 20) as usize])?;
            (p, true)
        }
        "free" => (0, true),
        "strcmp" | "strncmp" => {
            let lim = if n == "strncmp" { a2 as usize } else { 1 << 16 };
            let (x, y) = (m.cstr(a0, lim)?, m.cstr(a1, lim)?);
            (
                match x.cmp(&y) {
                    std::cmp::Ordering::Less => u64::MAX,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                },
                true,
            )
        }
        "memcmp" => {
            let mut x = vec![0u8; a2 as usize];
            let mut y = vec![0u8; a2 as usize];
            m.read(a0, &mut x)?;
            m.read(a1, &mut y)?;
            (
                match x.cmp(&y) {
                    std::cmp::Ordering::Less => u64::MAX,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                },
                true,
            )
        }
        "strcpy" | "__strcpy_chk" => {
            let mut s = m.cstr(a1, 1 << 20)?;
            s.push(0);
            m.write(a0, &s)?;
            (a0, true)
        }
        "objc_retain"
        | "objc_autorelease"
        | "objc_retainAutoreleasedReturnValue"
        | "objc_retainAutoreleaseReturnValue"
        | "objc_autoreleaseReturnValue"
        | "objc_retainAutorelease" => (a0, true),
        "objc_release" => (0, true),
        _ => (0, false),
    })
}

enum Flow {
    Next,
    Call(u64),
    Ret,
    Stop(String),
}

fn unsupported(w: u32, pc: u64) -> String {
    let (mn, ops) = reva_arch_render(pc, w);
    format!("instrucción no soportada en {pc:#x}: {mn} {ops} ({w:#010x})")
}

fn sext(v: u64, bits: u32) -> i64 {
    let s = 64 - bits;
    ((v << s) as i64) >> s
}

fn step(cpu: &mut Cpu, m: &mut Mem, w: u32, pc: u64, next: &mut u64) -> Result<Flow, String> {
    let rd = w & 31;
    let rn = (w >> 5) & 31;
    let rm = (w >> 16) & 31;
    let sf = w >> 31 == 1;

    // ---------------- saltos y sistema
    if w & 0x7c00_0000 == 0x1400_0000 {
        let t = pc.wrapping_add((sext(u64::from(w & 0x03ff_ffff), 26) << 2) as u64);
        return Ok(if w >> 31 == 1 {
            Flow::Call(t)
        } else {
            *next = t;
            Flow::Next
        });
    }
    if w & 0xff00_0010 == 0x5400_0000 {
        if cpu.cond(w & 0xf) {
            *next = pc.wrapping_add((sext(u64::from((w >> 5) & 0x7ffff), 19) << 2) as u64);
        }
        return Ok(Flow::Next);
    }
    if w & 0x7e00_0000 == 0x3400_0000 {
        let v = if sf {
            cpu.r(rd)
        } else {
            cpu.r(rd) & 0xffff_ffff
        };
        let nz = (w >> 24) & 1 == 1;
        if (v != 0) == nz {
            *next = pc.wrapping_add((sext(u64::from((w >> 5) & 0x7ffff), 19) << 2) as u64);
        }
        return Ok(Flow::Next);
    }
    if w & 0x7e00_0000 == 0x3600_0000 {
        let bit = ((w >> 19) & 0x1f) | ((w >> 31) << 5);
        let nz = (w >> 24) & 1 == 1;
        if ((cpu.r(rd) >> bit) & 1 == 1) == nz {
            *next = pc.wrapping_add((sext(u64::from((w >> 5) & 0x3fff), 14) << 2) as u64);
        }
        return Ok(Flow::Next);
    }
    if w & 0xfe00_0000 == 0xd600_0000 {
        let opc = (w >> 21) & 0xf;
        let target = cpu.r(rn);
        return Ok(match opc {
            0 | 8 => {
                *next = target;
                Flow::Next
            }
            1 | 9 => Flow::Call(target),
            2 | 10 => {
                *next = if rn == 31 { cpu.r(30) } else { target }; // RETAA/RETAB usan x30
                Flow::Ret
            }
            _ => return Err(unsupported(w, pc)),
        });
    }
    if w & 0xffe0_001f == 0xd400_0001 {
        return Ok(Flow::Stop(format!(
            "svc (syscall {}) en {pc:#x}",
            cpu.r(16)
        )));
    }
    if w & 0xffe0_0000 == 0xd420_0000 || w & 0xffff_0000 == 0 {
        return Ok(Flow::Stop(format!("trap (brk/udf) en {pc:#x}")));
    }
    if w & 0xffff_f01f == 0xd503_201f
        || w & 0xfffff0ff == 0xd503_309f
        || w == 0xd503_233f
        || w == 0xd503_23bf
    {
        return Ok(Flow::Next); // hints: nop, pacibsp, autibsp, barreras
    }
    if w & 0xffc0_0000 == 0xd500_0000 {
        if (w >> 21) & 1 == 1 {
            cpu.w(rd, 0, true); // MRS → 0
        }
        return Ok(Flow::Next);
    }

    // ---------------- datos con inmediato
    if w & 0x1f00_0000 == 0x1000_0000 {
        let imm = sext(u64::from(((w >> 29) & 3) | (((w >> 5) & 0x7ffff) << 2)), 21);
        let v = if w >> 31 == 1 {
            (pc & !0xfff).wrapping_add((imm << 12) as u64)
        } else {
            pc.wrapping_add(imm as u64)
        };
        cpu.w(rd, v, true);
        return Ok(Flow::Next);
    }
    if w & 0x1f00_0000 == 0x1100_0000 {
        let sub = (w >> 30) & 1 == 1;
        let s = (w >> 29) & 1 == 1;
        let imm = u64::from((w >> 10) & 0xfff) << if (w >> 22) & 1 == 1 { 12 } else { 0 };
        let a = cpu.r_sp(rn);
        let (r, f) = if sub {
            add_with_carry(a, !imm, true, sf)
        } else {
            add_with_carry(a, imm, false, sf)
        };
        if s {
            cpu.set_nzcv(f);
            cpu.w(rd, r, sf);
        } else {
            cpu.w_sp(rd, r, sf);
        }
        return Ok(Flow::Next);
    }
    if w & 0x1f80_0000 == 0x1200_0000 {
        let opc = (w >> 29) & 3;
        let imm = bitmask((w >> 22) & 1, (w >> 10) & 0x3f, (w >> 16) & 0x3f, sf)
            .ok_or_else(|| unsupported(w, pc))?;
        let a = cpu.r(rn);
        let r = match opc {
            0 | 3 => a & imm,
            1 => a | imm,
            _ => a ^ imm,
        };
        let r = if sf { r } else { r & 0xffff_ffff };
        if opc == 3 {
            let neg = if sf { r >> 63 } else { r >> 31 } & 1 == 1;
            cpu.set_nzcv((u32::from(neg) << 3) | (u32::from(r == 0) << 2));
            cpu.w(rd, r, sf);
        } else {
            cpu.w_sp(rd, r, sf);
        }
        return Ok(Flow::Next);
    }
    if w & 0x1f80_0000 == 0x1280_0000 {
        let opc = (w >> 29) & 3;
        let hw = (w >> 21) & 3;
        let imm = u64::from((w >> 5) & 0xffff) << (hw * 16);
        let v = match opc {
            0 => !imm,
            2 => imm,
            3 => (cpu.r(rd) & !(0xffffu64 << (hw * 16))) | imm,
            _ => return Err(unsupported(w, pc)),
        };
        cpu.w(rd, v, sf);
        return Ok(Flow::Next);
    }
    if w & 0x1f80_0000 == 0x1300_0000 {
        let opc = (w >> 29) & 3;
        let immr = (w >> 16) & 0x3f;
        let imms = (w >> 10) & 0x3f;
        let bits = if sf { 64 } else { 32 };
        let src = if sf {
            cpu.r(rn)
        } else {
            cpu.r(rn) & 0xffff_ffff
        };
        let dst = cpu.r(rd);
        let mask = |n: u32| if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
        let r = if imms >= immr {
            // extraer campo [immr, imms] a la posición 0
            let width = imms - immr + 1;
            let field = (src >> immr) & mask(width);
            match opc {
                0 => (sext(field, width) as u64) & mask(bits),
                1 => (dst & !mask(width)) | field,
                _ => field,
            }
        } else {
            // insertar los imms+1 bits bajos en la posición bits-immr
            let width = imms + 1;
            let pos = bits - immr;
            let field = (src & mask(width)) << pos;
            match opc {
                0 => (sext(src & mask(width), width) as u64).wrapping_shl(pos) & mask(bits),
                1 => (dst & !(mask(width) << pos)) | field,
                _ => field & mask(bits),
            }
        };
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }
    if w & 0x1f80_0000 == 0x1380_0000 {
        let lsb = (w >> 10) & 0x3f;
        let (hi, lo) = (cpu.r(rn), cpu.r(rm));
        let r = if sf {
            if lsb == 0 {
                lo
            } else {
                (lo >> lsb) | (hi << (64 - lsb))
            }
        } else {
            let c = ((hi & 0xffff_ffff) << 32) | (lo & 0xffff_ffff);
            (c >> lsb) & 0xffff_ffff
        };
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }

    // ---------------- cargas y almacenamientos
    if w & 0x0a00_0000 == 0x0800_0000 {
        return ldst(cpu, m, w, pc).map(|_| Flow::Next);
    }

    // ---------------- datos con registros
    if w & 0x1f00_0000 == 0x0a00_0000 {
        let opc = (w >> 29) & 3;
        let b = shift(cpu.r(rm), (w >> 22) & 3, (w >> 10) & 0x3f, sf);
        let b = if (w >> 21) & 1 == 1 { !b } else { b };
        let a = cpu.r(rn);
        let r = match opc {
            0 | 3 => a & b,
            1 => a | b,
            _ => a ^ b,
        };
        let r = if sf { r } else { r & 0xffff_ffff };
        if opc == 3 {
            let neg = if sf { r >> 63 } else { r >> 31 } & 1 == 1;
            cpu.set_nzcv((u32::from(neg) << 3) | (u32::from(r == 0) << 2));
        }
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }
    if w & 0x1f00_0000 == 0x0b00_0000 {
        let sub = (w >> 30) & 1 == 1;
        let s = (w >> 29) & 1 == 1;
        let ext = (w >> 21) & 1 == 1;
        let (a, b) = if ext {
            (
                cpu.r_sp(rn),
                extend(cpu.r(rm), (w >> 13) & 7, (w >> 10) & 7),
            )
        } else {
            (
                cpu.r(rn),
                shift(cpu.r(rm), (w >> 22) & 3, (w >> 10) & 0x3f, sf),
            )
        };
        let (r, f) = if sub {
            add_with_carry(a, !b, true, sf)
        } else {
            add_with_carry(a, b, false, sf)
        };
        if s {
            cpu.set_nzcv(f);
            cpu.w(rd, r, sf);
        } else if ext {
            cpu.w_sp(rd, r, sf);
        } else {
            cpu.w(rd, r, sf);
        }
        return Ok(Flow::Next);
    }
    if w & 0x1fe0_0000 == 0x1a00_0000 {
        let sub = (w >> 30) & 1 == 1;
        let b = if sub { !cpu.r(rm) } else { cpu.r(rm) };
        let (r, f) = add_with_carry(cpu.r(rn), b, cpu.c, sf);
        if (w >> 29) & 1 == 1 {
            cpu.set_nzcv(f);
        }
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }
    if w & 0x1fe0_0000 == 0x1a40_0000 {
        // CCMN / CCMP
        let cond = (w >> 12) & 0xf;
        if cpu.cond(cond) {
            let b = if (w >> 11) & 1 == 1 {
                u64::from(rm)
            } else {
                cpu.r(rm)
            };
            let sub = (w >> 30) & 1 == 1;
            let (_, f) = if sub {
                add_with_carry(cpu.r(rn), !b, true, sf)
            } else {
                add_with_carry(cpu.r(rn), b, false, sf)
            };
            cpu.set_nzcv(f);
        } else {
            cpu.set_nzcv(w & 0xf);
        }
        return Ok(Flow::Next);
    }
    if w & 0x1fe0_0000 == 0x1a80_0000 {
        let op = (w >> 30) & 1;
        let op2 = (w >> 10) & 3;
        let r = if cpu.cond((w >> 12) & 0xf) {
            cpu.r(rn)
        } else {
            let b = cpu.r(rm);
            match (op, op2) {
                (0, 0) => b,
                (0, 1) => b.wrapping_add(1),
                (1, 0) => !b,
                (1, 1) => b.wrapping_neg(),
                _ => return Err(unsupported(w, pc)),
            }
        };
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }
    if w & 0x5fe0_0000 == 0x1ac0_0000 {
        let op = (w >> 10) & 0x3f;
        let (a, b) = (cpu.r(rn), cpu.r(rm));
        let (a, b) = if sf {
            (a, b)
        } else {
            (a & 0xffff_ffff, b & 0xffff_ffff)
        };
        let r = match op {
            2 => a.checked_div(b).unwrap_or(0),
            3 => {
                if sf {
                    (a as i64).checked_div(b as i64).unwrap_or(0) as u64
                } else {
                    ((a as u32 as i32).checked_div(b as u32 as i32).unwrap_or(0)) as u32 as u64
                }
            }
            8..=11 => shift(a, op - 8, (b % if sf { 64 } else { 32 }) as u32, sf),
            12 => a, // PACGA y similares: sin efecto
            _ => return Err(unsupported(w, pc)),
        };
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }
    if w & 0x5fe0_0000 == 0x5ac0_0000 {
        let op2 = (w >> 16) & 0x1f;
        let op = (w >> 10) & 0x3f;
        if op2 == 1 {
            return Ok(Flow::Next); // PAC*/AUT*/XPAC*: los punteros ya están sin firmar
        }
        let a = if sf {
            cpu.r(rn)
        } else {
            cpu.r(rn) & 0xffff_ffff
        };
        let r = match op {
            0 => {
                if sf {
                    a.reverse_bits()
                } else {
                    (a as u32).reverse_bits() as u64
                }
            }
            1 => {
                let b = a.to_le_bytes();
                let mut o = [0u8; 8];
                for i in (0..8).step_by(2) {
                    if let (Some(x), Some(y)) = (b.get(i), b.get(i + 1)) {
                        if let Some(d) = o.get_mut(i) {
                            *d = *y;
                        }
                        if let Some(d) = o.get_mut(i + 1) {
                            *d = *x;
                        }
                    }
                }
                u64::from_le_bytes(o)
            }
            2 => {
                if sf {
                    let lo = (a as u32).swap_bytes() as u64;
                    let hi = ((a >> 32) as u32).swap_bytes() as u64;
                    (hi << 32) | lo
                } else {
                    (a as u32).swap_bytes() as u64
                }
            }
            3 => a.swap_bytes(),
            4 => {
                if sf {
                    u64::from(a.leading_zeros())
                } else {
                    u64::from((a as u32).leading_zeros())
                }
            }
            _ => return Err(unsupported(w, pc)),
        };
        cpu.w(rd, r, sf);
        return Ok(Flow::Next);
    }
    if w & 0x1f00_0000 == 0x1b00_0000 {
        let op31 = (w >> 21) & 7;
        let o0 = (w >> 15) & 1;
        let ra = (w >> 10) & 31;
        let (a, b, c) = (cpu.r(rn), cpu.r(rm), cpu.r(ra));
        let r = match (op31, o0) {
            (0, 0) => c.wrapping_add(a.wrapping_mul(b)),
            (0, 1) => c.wrapping_sub(a.wrapping_mul(b)),
            (1, 0) => c.wrapping_add(((a as u32 as i32 as i64) * (b as u32 as i32 as i64)) as u64),
            (1, 1) => c.wrapping_sub(((a as u32 as i32 as i64) * (b as u32 as i32 as i64)) as u64),
            (2, 0) => (((a as i64 as i128) * (b as i64 as i128)) >> 64) as u64,
            (5, 0) => c.wrapping_add((a & 0xffff_ffff) * (b & 0xffff_ffff)),
            (5, 1) => c.wrapping_sub((a & 0xffff_ffff) * (b & 0xffff_ffff)),
            (6, 0) => (((a as u128) * (b as u128)) >> 64) as u64,
            _ => return Err(unsupported(w, pc)),
        };
        cpu.w(rd, r, sf || op31 != 0);
        return Ok(Flow::Next);
    }

    // ---------------- SIMD mínimo
    if w & 0x9ff8_0c00 == 0x0f00_0400 || w & 0xbff8_fc00 == 0x2f00_e400 {
        // MOVI: solo el caso #0 (inicialización a cero)
        let imm8 = ((w >> 11) & 0xe0) | ((w >> 5) & 0x1f);
        if imm8 == 0 || w & 0xbff8_fc00 == 0x2f00_e400 && imm8 == 0 {
            if let Some(v) = cpu.vreg.get_mut(rd as usize) {
                *v = 0;
            }
            return Ok(Flow::Next);
        }
        return Err(unsupported(w, pc));
    }
    if w & 0xffff_fc00 == 0x9e67_0000 {
        let x = u128::from(cpu.r(rn));
        if let Some(v) = cpu.vreg.get_mut(rd as usize) {
            *v = x;
        }
        return Ok(Flow::Next);
    }
    if w & 0xffff_fc00 == 0x9e66_0000 {
        let v = cpu.vreg.get(rn as usize).copied().unwrap_or(0) as u64;
        cpu.w(rd, v, true);
        return Ok(Flow::Next);
    }
    if w & 0xffe0_fc00 == 0x4ea0_1c00 || w & 0xffe0_fc00 == 0x0ea0_1c00 {
        // mov vD, vN (orr)
        if rn == rm {
            let v = cpu.vreg.get(rn as usize).copied().unwrap_or(0);
            if let Some(d) = cpu.vreg.get_mut(rd as usize) {
                *d = if w >> 30 & 1 == 1 {
                    v
                } else {
                    v & u128::from(u64::MAX)
                };
            }
            return Ok(Flow::Next);
        }
    }
    Err(unsupported(w, pc))
}

fn ldst(cpu: &mut Cpu, m: &mut Mem, w: u32, pc: u64) -> Result<(), String> {
    let rt = w & 31;
    let rn = (w >> 5) & 31;
    let vbit = (w >> 26) & 1 == 1;
    // LDR literal
    if w & 0x3b00_0000 == 0x1800_0000 {
        let addr = pc.wrapping_add((sext(u64::from((w >> 5) & 0x7ffff), 19) << 2) as u64);
        let opc = w >> 30;
        if vbit {
            let n = [4usize, 8, 16]
                .get(opc as usize)
                .copied()
                .ok_or_else(|| unsupported(w, pc))?;
            let mut b = [0u8; 16];
            m.read(addr, b.get_mut(..n).ok_or("tamaño")?)?;
            if let Some(v) = cpu.vreg.get_mut(rt as usize) {
                *v = u128::from_le_bytes(b);
            }
            return Ok(());
        }
        match opc {
            0 => {
                let v = m.rn(addr, 4)?;
                cpu.w(rt, v, false);
            }
            1 => {
                let v = m.r64(addr)?;
                cpu.w(rt, v, true);
            }
            2 => {
                let v = m.rn(addr, 4)?;
                cpu.w(rt, sext(v, 32) as u64, true);
            }
            _ => {} // PRFM
        }
        return Ok(());
    }
    // Pares
    if w & 0x3a00_0000 == 0x2800_0000 {
        let opc = w >> 30;
        let l = (w >> 22) & 1 == 1;
        let idx = (w >> 23) & 3;
        let rt2 = (w >> 10) & 31;
        let size: u64 = if vbit {
            4 << opc
        } else if opc == 2 {
            8
        } else {
            4
        };
        let off = sext(u64::from((w >> 15) & 0x7f), 7) * size as i64;
        let base = cpu.r_sp(rn);
        let addr = if idx == 1 {
            base
        } else {
            base.wrapping_add(off as u64)
        };
        for (k, r) in [rt, rt2].into_iter().enumerate() {
            let a = addr + k as u64 * size;
            if vbit {
                if l {
                    let mut b = [0u8; 16];
                    m.read(a, b.get_mut(..size as usize).ok_or("tamaño")?)?;
                    if let Some(v) = cpu.vreg.get_mut(r as usize) {
                        *v = u128::from_le_bytes(b);
                    }
                } else {
                    let v = cpu.vreg.get(r as usize).copied().unwrap_or(0).to_le_bytes();
                    m.write(a, v.get(..size as usize).ok_or("tamaño")?)?;
                }
            } else if l {
                let v = m.rn(a, size as usize)?;
                let v = if opc == 1 { sext(v, 32) as u64 } else { v };
                cpu.w(r, v, size == 8 || opc == 1);
            } else {
                m.wn(a, cpu.r(r), size as usize)?;
            }
        }
        if idx == 1 || idx == 3 {
            cpu.w_sp(rn, base.wrapping_add(off as u64), true);
        }
        return Ok(());
    }
    // Exclusivas / acquire-release
    if w & 0x3f00_0000 == 0x0800_0000 {
        let size = 1usize << (w >> 30);
        let l = (w >> 22) & 1 == 1;
        let o2 = (w >> 23) & 1;
        let addr = cpu.r_sp(rn);
        if l {
            let v = m.rn(addr, size)?;
            cpu.w(rt, v, true);
        } else {
            m.wn(addr, cpu.r(rt), size)?;
            if o2 == 0 {
                cpu.w((w >> 16) & 31, 0, false); // STXR: éxito
            }
        }
        return Ok(());
    }
    // Registro: inmediato sin signo, imm9 (pre/post/sin escalar) o registro
    if w & 0x3b00_0000 == 0x3800_0000 || w & 0x3b00_0000 == 0x3900_0000 {
        let size_bits = w >> 30;
        let opc = (w >> 22) & 3;
        let (bytes, is_v128) = if vbit && size_bits == 0 && opc & 2 != 0 {
            (16usize, true)
        } else {
            (1usize << size_bits, false)
        };
        let base = cpu.r_sp(rn);
        let mut wb: Option<u64> = None;
        let addr = if (w >> 24) & 1 == 1 {
            base.wrapping_add(u64::from((w >> 10) & 0xfff) * bytes as u64)
        } else if (w >> 21) & 1 == 0 {
            let imm = sext(u64::from((w >> 12) & 0x1ff), 9) as u64;
            match (w >> 10) & 3 {
                1 => {
                    wb = Some(base.wrapping_add(imm));
                    base
                }
                3 => {
                    let a = base.wrapping_add(imm);
                    wb = Some(a);
                    a
                }
                _ => base.wrapping_add(imm),
            }
        } else if (w >> 10) & 3 == 2 {
            let opt = (w >> 13) & 7;
            let s = (w >> 12) & 1 == 1;
            let amt = if s { bytes.trailing_zeros() } else { 0 };
            base.wrapping_add(extend(cpu.r((w >> 16) & 31), opt, amt))
        } else {
            return Err(unsupported(w, pc)); // atómicos LDADD/SWP…
        };
        if vbit {
            let load = opc & 1 == 1;
            if load {
                let mut b = [0u8; 16];
                m.read(addr, b.get_mut(..bytes).ok_or("tamaño")?)?;
                if let Some(v) = cpu.vreg.get_mut(rt as usize) {
                    *v = u128::from_le_bytes(b);
                }
            } else {
                let v = cpu
                    .vreg
                    .get(rt as usize)
                    .copied()
                    .unwrap_or(0)
                    .to_le_bytes();
                m.write(addr, v.get(..bytes).ok_or("tamaño")?)?;
            }
            let _ = is_v128;
        } else {
            match opc {
                0 => m.wn(addr, cpu.r(rt), bytes)?,
                1 => {
                    let v = m.rn(addr, bytes)?;
                    cpu.w(rt, v, bytes == 8);
                }
                2 if size_bits == 3 => {} // PRFM
                2 => {
                    let v = m.rn(addr, bytes)?;
                    cpu.w(rt, sext(v, (bytes * 8) as u32) as u64, true);
                }
                _ => {
                    let v = m.rn(addr, bytes)?;
                    cpu.w(rt, sext(v, (bytes * 8) as u32) as u64 & 0xffff_ffff, false);
                }
            }
        }
        if let Some(nb) = wb {
            cpu.w_sp(rn, nb, true);
        }
        return Ok(());
    }
    Err(unsupported(w, pc))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn bitmask_matches_known_encodings() {
        // and w0, w0, #0xff → N=0 immr=0 imms=7
        assert_eq!(bitmask(0, 7, 0, false), Some(0xff));
        // orr x0, xzr, #0x5555555555555555 → N=0 immr=0 imms=0b111100
        assert_eq!(bitmask(0, 0x3c, 0, true), Some(0x5555_5555_5555_5555));
        // and x0, x0, #0xfffffffffffffff0 → N=1 immr=60 imms=59
        assert_eq!(bitmask(1, 59, 60, true), Some(0xffff_ffff_ffff_fff0));
    }

    #[test]
    fn flags_and_conditions() {
        let (r, f) = add_with_carry(5, !5, true, true); // 5 - 5
        assert_eq!(r, 0);
        let mut c = Cpu {
            x: [0; 31],
            sp: 0,
            pc: 0,
            n: false,
            z: false,
            c: false,
            v: false,
            vreg: [0; 32],
        };
        c.set_nzcv(f);
        assert!(c.cond(0) && c.cond(2) && !c.cond(11)); // eq, hs (cs), !lt
        let (_, f) = add_with_carry(3, !5, true, false); // 3 - 5 (32 bits)
        c.set_nzcv(f);
        assert!(c.cond(11) && c.cond(3)); // lt, lo
    }

    #[test]
    fn args_parse() {
        assert!(matches!(Arg::parse("0x10").unwrap(), Arg::Int(16)));
        assert!(matches!(Arg::parse("-1").unwrap(), Arg::Int(u64::MAX)));
        assert!(matches!(Arg::parse("\"ab\"").unwrap(), Arg::Bytes(b) if b == b"ab\0"));
        assert!(matches!(Arg::parse("buf:64").unwrap(), Arg::Buffer(64)));
        assert!(matches!(Arg::parse("hex:de ad").unwrap(), Arg::Bytes(b) if b == [0xde, 0xad]));
        assert!(Arg::parse("zz").is_err());
    }
}
