//! Lectura de bytes con comprobación de límites.
//!
//! Todo acceso a datos del binario pasa por aquí. Nunca indexamos
//! slices directamente: un binario hostil no debe poder tumbar Reva.

use crate::error::{MachoError, Result};

/// Vista little/big-endian sobre un slice de bytes.
#[derive(Clone, Copy)]
pub struct Bytes<'a> {
    data: &'a [u8],
    big_endian: bool,
}

impl<'a> Bytes<'a> {
    pub fn le(data: &'a [u8]) -> Self {
        Self {
            data,
            big_endian: false,
        }
    }

    pub fn be(data: &'a [u8]) -> Self {
        Self {
            data,
            big_endian: true,
        }
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn raw(&self) -> &'a [u8] {
        self.data
    }

    /// Sub-slice `[off, off+len)` comprobado.
    pub fn slice(&self, off: u64, len: u64, what: &'static str) -> Result<&'a [u8]> {
        let oob = || MachoError::OutOfBounds {
            what,
            offset: off,
            len,
            size: self.data.len() as u64,
        };
        let start = usize::try_from(off).map_err(|_| oob())?;
        let l = usize::try_from(len).map_err(|_| oob())?;
        let end = start.checked_add(l).ok_or_else(oob)?;
        self.data.get(start..end).ok_or_else(oob)
    }

    /// Nueva vista `Bytes` sobre un sub-rango, conservando el endianness.
    pub fn sub(&self, off: u64, len: u64, what: &'static str) -> Result<Bytes<'a>> {
        Ok(Bytes {
            data: self.slice(off, len, what)?,
            big_endian: self.big_endian,
        })
    }

    fn array<const N: usize>(&self, off: u64, what: &'static str) -> Result<[u8; N]> {
        let s = self.slice(off, N as u64, what)?;
        let mut out = [0u8; N];
        out.copy_from_slice(s);
        Ok(out)
    }

    pub fn u8(&self, off: u64, what: &'static str) -> Result<u8> {
        Ok(self.array::<1>(off, what)?[0])
    }

    pub fn u16(&self, off: u64, what: &'static str) -> Result<u16> {
        let a = self.array::<2>(off, what)?;
        Ok(if self.big_endian {
            u16::from_be_bytes(a)
        } else {
            u16::from_le_bytes(a)
        })
    }

    pub fn u32(&self, off: u64, what: &'static str) -> Result<u32> {
        let a = self.array::<4>(off, what)?;
        Ok(if self.big_endian {
            u32::from_be_bytes(a)
        } else {
            u32::from_le_bytes(a)
        })
    }

    pub fn i32(&self, off: u64, what: &'static str) -> Result<i32> {
        Ok(self.u32(off, what)? as i32)
    }

    pub fn u64(&self, off: u64, what: &'static str) -> Result<u64> {
        let a = self.array::<8>(off, what)?;
        Ok(if self.big_endian {
            u64::from_be_bytes(a)
        } else {
            u64::from_le_bytes(a)
        })
    }

    /// Lee un campo de nombre de tamaño fijo (p. ej. `segname[16]`),
    /// cortando en el primer NUL. Bytes no UTF-8 se sustituyen.
    pub fn fixed_str(&self, off: u64, len: u64, what: &'static str) -> Result<String> {
        let s = self.slice(off, len, what)?;
        let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        Ok(String::from_utf8_lossy(s.get(..end).unwrap_or_default()).into_owned())
    }

    /// Lee una C-string terminada en NUL, con longitud máxima `max`.
    /// Devuelve `None` si no hay terminador dentro del límite.
    pub fn cstr(&self, off: u64, max: usize) -> Option<&'a [u8]> {
        let start = usize::try_from(off).ok()?;
        let rest = self.data.get(start..)?;
        let window = rest.get(..rest.len().min(max))?;
        let end = window.iter().position(|&b| b == 0)?;
        window.get(..end)
    }

    /// Como [`Bytes::cstr`] pero devuelve `String` (lossy).
    pub fn cstring(&self, off: u64, max: usize) -> Option<String> {
        self.cstr(off, max)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

/// Cursor secuencial para formatos con varint (ULEB/SLEB): export trie,
/// opcodes de bind/rebase, `LC_FUNCTION_STARTS`.
pub struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn is_eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    pub fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    /// ULEB128. Rechaza codificaciones de más de 10 bytes (overflow).
    pub fn uleb(&mut self) -> Option<u64> {
        let mut result: u64 = 0;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            if shift >= 64 {
                return None;
            }
            result |= u64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return Some(result);
            }
        }
    }

    /// SLEB128.
    pub fn sleb(&mut self) -> Option<i64> {
        let mut result: i64 = 0;
        let mut shift = 0u32;
        let mut byte;
        loop {
            byte = self.u8()?;
            if shift >= 64 {
                return None;
            }
            result |= i64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        if shift < 64 && (byte & 0x40) != 0 {
            result |= -1i64 << shift;
        }
        Some(result)
    }

    /// C-string terminada en NUL desde la posición actual.
    pub fn cstr(&mut self) -> Option<&'a [u8]> {
        let rest = self.data.get(self.pos..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        self.pos += end + 1;
        rest.get(..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_checked() {
        let b = Bytes::le(&[1, 2, 3, 4]);
        assert_eq!(b.u32(0, "t").ok(), Some(0x0403_0201));
        assert!(b.u32(1, "t").is_err());
        assert!(b.u64(0, "t").is_err());
        assert!(b.slice(u64::MAX, 2, "t").is_err());
        assert!(b.slice(2, u64::MAX, "t").is_err());
    }

    #[test]
    fn big_endian() {
        let b = Bytes::be(&[0xca, 0xfe, 0xba, 0xbe]);
        assert_eq!(b.u32(0, "t").ok(), Some(0xcafe_babe));
    }

    #[test]
    fn leb128() {
        let mut c = Cursor::new(&[0xe5, 0x8e, 0x26]);
        assert_eq!(c.uleb(), Some(624_485));
        let mut c = Cursor::new(&[0xc0, 0xbb, 0x78]);
        assert_eq!(c.sleb(), Some(-123_456));
        // Varint infinito → None, no pánico.
        let mut c = Cursor::new(&[0xff; 20]);
        assert_eq!(c.uleb(), None);
    }

    #[test]
    fn cstrings() {
        let b = Bytes::le(b"abc\0def");
        assert_eq!(b.cstring(0, 64).as_deref(), Some("abc"));
        assert_eq!(b.cstring(4, 64), None); // sin terminador
        assert_eq!(b.cstring(0, 2), None); // límite
        assert_eq!(b.fixed_str(0, 7, "t").ok().as_deref(), Some("abc"));
    }
}
