//! Lectura acotada de bytes, LEB128, strings, hashes y ZIP.

use std::io::Read;

/// Lector con límites: toda lectura devuelve `None` en vez de salirse.
#[derive(Clone)]
pub struct Rd<'a> {
    pub b: &'a [u8],
    pub pos: usize,
}

impl<'a> Rd<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Rd { b, pos: 0 }
    }
    pub fn at(b: &'a [u8], pos: usize) -> Self {
        Rd { b, pos }
    }
    pub fn left(&self) -> usize {
        self.b.len().saturating_sub(self.pos)
    }
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(s)
    }
    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.bytes(n).map(|_| ())
    }
    pub fn u8(&mut self) -> Option<u8> {
        self.bytes(1).and_then(|b| b.first().copied())
    }
    pub fn u16le(&mut self) -> Option<u16> {
        self.bytes(2)
            .and_then(|b| b.try_into().ok())
            .map(u16::from_le_bytes)
    }
    pub fn u32le(&mut self) -> Option<u32> {
        self.bytes(4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    }
    pub fn u64le(&mut self) -> Option<u64> {
        self.bytes(8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes)
    }
    pub fn i32le(&mut self) -> Option<i32> {
        self.u32le().map(|v| v as i32)
    }
    pub fn u16be(&mut self) -> Option<u16> {
        self.bytes(2)
            .and_then(|b| b.try_into().ok())
            .map(u16::from_be_bytes)
    }
    pub fn u32be(&mut self) -> Option<u32> {
        self.bytes(4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_be_bytes)
    }
    pub fn u64be(&mut self) -> Option<u64> {
        self.bytes(8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_be_bytes)
    }
    pub fn uleb(&mut self) -> Option<u64> {
        let mut r = 0u64;
        let mut sh = 0u32;
        loop {
            let b = self.u8()?;
            if sh < 64 {
                r |= u64::from(b & 0x7f) << sh;
            }
            sh += 7;
            if b & 0x80 == 0 || sh > 70 {
                return Some(r);
            }
        }
    }
    pub fn sleb(&mut self) -> Option<i64> {
        let mut r = 0i64;
        let mut sh = 0u32;
        loop {
            let b = self.u8()?;
            if sh < 64 {
                r |= i64::from(b & 0x7f) << sh;
            }
            sh += 7;
            if b & 0x80 == 0 {
                if sh < 64 && b & 0x40 != 0 {
                    r |= -1i64 << sh;
                }
                return Some(r);
            }
            if sh > 70 {
                return Some(r);
            }
        }
    }
    /// String terminada en NUL (máx. `max` bytes).
    pub fn cstr(&mut self, max: usize) -> Option<String> {
        let rest = self.b.get(self.pos..)?;
        let n = rest.iter().take(max).position(|&c| c == 0)?;
        let s = String::from_utf8_lossy(rest.get(..n)?).into_owned();
        self.pos += n + 1;
        Some(s)
    }
}

pub fn cstr_at(b: &[u8], off: usize, max: usize) -> Option<String> {
    Rd::at(b, off).cstr(max)
}

pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

pub fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).rposition(|w| w == needle)
}

pub fn find_all(hay: &[u8], needle: &[u8], max: usize) -> Vec<usize> {
    let mut v = Vec::new();
    if needle.is_empty() || hay.len() < needle.len() {
        return v;
    }
    let mut i = 0;
    while let Some(p) = find(hay.get(i..).unwrap_or(&[]), needle) {
        v.push(i + p);
        i += p + 1;
        if v.len() >= max {
            break;
        }
    }
    v
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn sha256(b: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(b))
}

pub fn sha1(b: &[u8]) -> String {
    use sha1::Digest;
    hex(&sha1::Sha1::digest(b))
}

pub fn md5(b: &[u8]) -> String {
    use md5::Digest;
    hex(&md5::Md5::digest(b))
}

/// Strings imprimibles (ASCII) de al menos `min` caracteres.
pub fn ascii_strings(b: &[u8], min: usize, max_count: usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, &c) in b.iter().enumerate() {
        let ok = (0x20..0x7f).contains(&c) || c == b'\t';
        match (ok, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if i - s >= min {
                    out.push((
                        s,
                        String::from_utf8_lossy(b.get(s..i).unwrap_or(&[])).into_owned(),
                    ));
                    if out.len() >= max_count {
                        return out;
                    }
                }
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        if b.len() - s >= min {
            out.push((
                s,
                String::from_utf8_lossy(b.get(s..).unwrap_or(&[])).into_owned(),
            ));
        }
    }
    out
}

/// Entradas de un ZIP: nombre, tamaño y (si no es enorme) contenido.
pub struct ZipFile {
    pub name: String,
    pub size: u64,
    pub compressed: u64,
    pub data: Option<Vec<u8>>,
}

pub fn is_zip(b: &[u8]) -> bool {
    b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06")
}

/// Lee un ZIP; carga en memoria los ficheros que cumplan `want` (y ≤ `max_each` bytes).
pub fn read_zip(
    b: &[u8],
    want: &dyn Fn(&str) -> bool,
    max_each: u64,
) -> Result<Vec<ZipFile>, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).map_err(|e| format!("ZIP: {e}"))?;
    let mut out = Vec::new();
    for i in 0..z.len().min(200_000) {
        let mut f = match z.by_index(i) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let name = f.name().to_string();
        let size = f.size();
        let compressed = f.compressed_size();
        let data = if want(&name) && size <= max_each {
            let mut v = Vec::with_capacity(size as usize);
            f.read_to_end(&mut v).ok().map(|_| v)
        } else {
            None
        };
        out.push(ZipFile {
            name,
            size,
            compressed,
            data,
        });
    }
    Ok(out)
}

pub fn zlib_decompress(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut d = flate2::read::ZlibDecoder::new(b);
    let mut out = Vec::new();
    d.by_ref().take(max as u64).read_to_end(&mut out).ok()?;
    Some(out)
}

pub fn gzip_decompress(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut d = flate2::read::GzDecoder::new(b);
    let mut out = Vec::new();
    d.by_ref().take(max as u64).read_to_end(&mut out).ok()?;
    Some(out)
}

pub fn deflate_decompress(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut d = flate2::read::DeflateDecoder::new(b);
    let mut out = Vec::new();
    d.by_ref().take(max as u64).read_to_end(&mut out).ok()?;
    Some(out)
}

/// Secciones de un ejecutable (ELF/PE/Mach-O) por nombre: (nombre, offset, tamaño).
pub fn sections(b: &[u8]) -> Vec<(String, usize, usize)> {
    use goblin::Object;
    let mut v = Vec::new();
    match Object::parse(b) {
        Ok(Object::Elf(e)) => {
            for s in &e.section_headers {
                if s.sh_type == goblin::elf::section_header::SHT_NOBITS {
                    continue;
                }
                let name = e.shdr_strtab.get_at(s.sh_name).unwrap_or("").to_string();
                v.push((name, s.sh_offset as usize, s.sh_size as usize));
            }
        }
        Ok(Object::PE(p)) => {
            for s in &p.sections {
                let name = String::from_utf8_lossy(&s.name)
                    .trim_end_matches('\0')
                    .to_string();
                v.push((
                    name,
                    s.pointer_to_raw_data as usize,
                    s.size_of_raw_data as usize,
                ));
            }
        }
        Ok(Object::Mach(goblin::mach::Mach::Binary(m))) => {
            for seg in &m.segments {
                if let Ok(secs) = seg.sections() {
                    for (s, _) in secs {
                        let name =
                            format!("{},{}", s.segname().unwrap_or(""), s.name().unwrap_or(""));
                        v.push((name, s.offset as usize, s.size as usize));
                    }
                }
            }
        }
        _ => {}
    }
    v
}

pub fn section<'a>(b: &'a [u8], names: &[&str]) -> Option<&'a [u8]> {
    sections(b)
        .into_iter()
        .find(|(n, _, _)| {
            names
                .iter()
                .any(|w| n == w || n.ends_with(&format!(",{w}")))
        })
        .and_then(|(_, off, size)| b.get(off..off.checked_add(size)?))
}
