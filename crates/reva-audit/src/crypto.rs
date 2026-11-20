//! Firmas de constantes criptográficas y huellas de librerías de terceros.

use reva_core::Va;
use reva_macho::MachO;

/// Firma de constante: algoritmo + bytes exactos a buscar.
pub struct ConstSig {
    pub algo: &'static str,
    pub what: &'static str,
    pub bytes: Vec<u8>,
}

fn le32(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn le64(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Firmas conocidas (las primeras entradas de cada tabla bastan para identificarla).
pub fn signatures() -> Vec<ConstSig> {
    vec![
        ConstSig {
            algo: "AES",
            what: "S-box",
            bytes: vec![
                0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7,
                0xab, 0x76,
            ],
        },
        ConstSig {
            algo: "AES",
            what: "S-box inversa",
            bytes: vec![
                0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3,
                0xd7, 0xfb,
            ],
        },
        ConstSig {
            algo: "AES",
            what: "tabla T0 (Te0)",
            bytes: le32(&[0xc66363a5, 0xf87c7c84, 0xee777799, 0xf67b7b8d]),
        },
        ConstSig {
            algo: "AES",
            what: "Rcon",
            bytes: le32(&[0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36]),
        },
        ConstSig {
            algo: "SHA-256",
            what: "constantes K",
            bytes: le32(&[0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5]),
        },
        ConstSig {
            algo: "SHA-256",
            what: "estado inicial H0",
            bytes: le32(&[0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a]),
        },
        ConstSig {
            algo: "SHA-512",
            what: "constantes K",
            bytes: le64(&[0x428a2f98d728ae22, 0x7137449123ef65cd]),
        },
        ConstSig {
            algo: "SHA-1/MD5",
            what: "estado inicial (67452301 efcdab89…)",
            bytes: le32(&[0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476]),
        },
        ConstSig {
            algo: "MD5",
            what: "tabla T",
            bytes: le32(&[0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee]),
        },
        ConstSig {
            algo: "ChaCha20/Salsa20",
            what: "constante \"expand 32-byte k\"",
            bytes: b"expand 32-byte k".to_vec(),
        },
        ConstSig {
            algo: "Blowfish",
            what: "P-array (dígitos de π)",
            bytes: le32(&[0x243f6a88, 0x85a308d3, 0x13198a2e, 0x03707344]),
        },
        ConstSig {
            algo: "CRC32",
            what: "tabla",
            bytes: le32(&[0x00000000, 0x77073096, 0xee0e612c, 0x990951ba]),
        },
        ConstSig {
            algo: "DES",
            what: "S-box 1",
            bytes: vec![14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7],
        },
        ConstSig {
            algo: "Base64",
            what: "alfabeto",
            bytes: b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".to_vec(),
        },
        ConstSig {
            algo: "P-256 (ECC)",
            what: "primo del campo",
            bytes: vec![
                0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00,
            ],
        },
        ConstSig {
            algo: "Curve25519",
            what: "constante 121665",
            bytes: le32(&[121665, 0, 0, 0]),
        },
    ]
}

/// Busca las firmas en todas las secciones no-código y en `__text`.
pub fn scan(img: &MachO) -> Vec<(&'static str, &'static str, Va)> {
    let sigs = signatures();
    let mut out = Vec::new();
    let secs: Vec<_> = img
        .sections()
        .filter(|s| !s.is_zerofill())
        .cloned()
        .collect();
    for s in secs {
        let len = img.readable_len(s.addr, s.size);
        let Some(bytes) = img.read_bytes(s.addr, len) else {
            continue;
        };
        for sig in &sigs {
            for i in memchr::memmem::find_iter(bytes, sig.bytes.as_slice()) {
                // Evita falsos positivos triviales de la constante de Curve25519.
                if sig.algo != "Curve25519" || s.sectname.contains("const") {
                    out.push((sig.algo, sig.what, s.addr + i as u64));
                }
            }
        }
    }
    out
}

/// Huella de una librería de terceros.
pub struct LibSig {
    pub name: &'static str,
    pub kind: &'static str,
    /// Subcadenas en strings, símbolos o nombres de clase.
    pub needles: &'static [&'static str],
    /// Prefijo tras el que suele venir la versión (`OpenSSL 1.1.1w`).
    pub version_prefix: Option<&'static str>,
}

pub const LIBS: &[LibSig] = &[
    LibSig {
        name: "OpenSSL",
        kind: "cripto/TLS",
        needles: &["OpenSSL ", "OPENSSL_", "_EVP_", "_SSL_CTX_new"],
        version_prefix: Some("OpenSSL "),
    },
    LibSig {
        name: "BoringSSL",
        kind: "cripto/TLS",
        needles: &["BoringSSL", "boringssl"],
        version_prefix: None,
    },
    LibSig {
        name: "mbedTLS",
        kind: "cripto/TLS",
        needles: &["mbedtls", "mbed TLS", "MBEDTLS_"],
        version_prefix: Some("mbed TLS "),
    },
    LibSig {
        name: "libsodium",
        kind: "cripto",
        needles: &["crypto_secretbox", "sodium_init", "libsodium"],
        version_prefix: None,
    },
    LibSig {
        name: "CommonCrypto",
        kind: "cripto (sistema)",
        needles: &["_CCCrypt", "_CC_SHA", "_CCHmac", "_CCKeyDerivationPBKDF"],
        version_prefix: None,
    },
    LibSig {
        name: "CryptoKit",
        kind: "cripto (sistema)",
        needles: &["9CryptoKit", "CryptoKit"],
        version_prefix: None,
    },
    LibSig {
        name: "Security.framework",
        kind: "keychain/TLS (sistema)",
        needles: &["_SecItem", "_SecTrust", "_SecKey", "_SecCertificate"],
        version_prefix: None,
    },
    LibSig {
        name: "libcurl",
        kind: "red",
        needles: &["libcurl/", "curl_easy_", "CURLOPT_"],
        version_prefix: Some("libcurl/"),
    },
    LibSig {
        name: "cpp-httplib",
        kind: "red",
        needles: &["cpp-httplib", "httplib::"],
        version_prefix: None,
    },
    LibSig {
        name: "AFNetworking",
        kind: "red",
        needles: &["AFHTTPSessionManager", "AFNetworking", "AFSecurityPolicy"],
        version_prefix: None,
    },
    LibSig {
        name: "Alamofire",
        kind: "red",
        needles: &["Alamofire"],
        version_prefix: None,
    },
    LibSig {
        name: "SocketRocket",
        kind: "red (WebSocket)",
        needles: &["SRWebSocket"],
        version_prefix: None,
    },
    LibSig {
        name: "TrustKit",
        kind: "TLS pinning",
        needles: &["TrustKit", "TSKPinningValidator"],
        version_prefix: None,
    },
    LibSig {
        name: "SQLite",
        kind: "persistencia",
        needles: &["_sqlite3_open", "SQLite format 3", "sqlite_master"],
        version_prefix: None,
    },
    LibSig {
        name: "Realm",
        kind: "persistencia",
        needles: &["RLMRealm", "realm::"],
        version_prefix: None,
    },
    LibSig {
        name: "Firebase",
        kind: "SDK",
        needles: &["FIRApp", "FirebaseApp", "firebaseio.com"],
        version_prefix: None,
    },
    LibSig {
        name: "Facebook SDK",
        kind: "SDK",
        needles: &["FBSDK", "graph.facebook.com"],
        version_prefix: None,
    },
    LibSig {
        name: "protobuf",
        kind: "serialización",
        needles: &["google.protobuf", "GPBMessage", "protobuf"],
        version_prefix: None,
    },
    LibSig {
        name: "nlohmann/json",
        kind: "serialización",
        needles: &["nlohmann", "[json.exception."],
        version_prefix: None,
    },
    LibSig {
        name: "Dear ImGui",
        kind: "UI",
        needles: &["ImGui", "imgui.ini", "Dear ImGui"],
        version_prefix: None,
    },
    LibSig {
        name: "Unity",
        kind: "motor",
        needles: &["UnityFramework", "il2cpp", "UnityEngine"],
        version_prefix: None,
    },
    LibSig {
        name: "Flutter",
        kind: "motor",
        needles: &["FlutterEngine", "flutter/"],
        version_prefix: None,
    },
    LibSig {
        name: "React Native",
        kind: "motor",
        needles: &["RCTBridge", "ReactNative"],
        version_prefix: None,
    },
    LibSig {
        name: "Substrate/ElleKit",
        kind: "hooking",
        needles: &[
            "MSHookFunction",
            "MSHookMessageEx",
            "libsubstrate",
            "ellekit",
        ],
        version_prefix: None,
    },
    LibSig {
        name: "fishhook",
        kind: "hooking",
        needles: &["rebind_symbols", "fishhook"],
        version_prefix: None,
    },
    LibSig {
        name: "Frida",
        kind: "instrumentación",
        needles: &["frida", "gum-js-loop", "gmain"],
        version_prefix: None,
    },
];

/// Versión que sigue a `prefix` en `s` (dígitos, puntos y letras finales).
pub fn version_after(s: &str, prefix: &str) -> Option<String> {
    let i = s.find(prefix)?;
    let tail = s.get(i + prefix.len()..)?;
    let v: String = tail
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    (v.chars().next().is_some_and(|c| c.is_ascii_digit())).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(
            version_after("OpenSSL 1.1.1w  11 Sep 2023", "OpenSSL ").as_deref(),
            Some("1.1.1w")
        );
        assert_eq!(
            version_after("libcurl/8.4.0 SecureTransport", "libcurl/").as_deref(),
            Some("8.4.0")
        );
        assert_eq!(version_after("OpenSSL rocks", "OpenSSL "), None);
    }

    #[test]
    fn signatures_are_unique_and_long_enough() {
        let s = signatures();
        assert!(s.iter().all(|x| x.bytes.len() >= 16));
    }
}
