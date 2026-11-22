//! Modelo de evidencia: lo que hace que un agente pueda razonar sobre los
//! resultados de Reva sin inventar.
//!
//! Reglas:
//! - Toda conclusión lleva su respaldo ([`Location`]: dirección, fichero u offset).
//! - Se separa lo **observado** de lo **inferido** y de lo **desconocido** ([`Kind`]).
//! - La cobertura es explícita ([`Coverage`]): un conjunto vacío solo prueba
//!   ausencia si `status == Complete`.
//! - Si algo no se pudo determinar, va a [`Limitation`] con la razón.
//! - Identidad canónica: el mismo análisis produce el mismo `evidence_id`
//!   (digest SHA-256 del JSON canónico de operación + resultado + perfil + cobertura).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Versión del modelo de evidencia (sube si cambia el formato canónico).
pub const EVIDENCE_SCHEMA: &str = "reva.evidence/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Leído directamente del artefacto.
    Observed,
    /// Deducido a partir de observaciones (heurística).
    Inferred,
    /// No se pudo determinar.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Se examinó todo lo relevante: un vacío prueba ausencia.
    Complete,
    /// Se examinó una parte (paginación, límites): no concluir ausencia.
    Partial,
    /// No se sabe qué se cubrió (proveedor sin cobertura declarada, formato parcial…).
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Coverage {
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examined: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// Paginación: siguiente `offset` (si quedan elementos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<u64>,
    /// `true` si no quedan más elementos.
    pub exhausted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Coverage {
    pub fn complete(n: u64) -> Self {
        Coverage {
            status: Status::Complete,
            examined: Some(n),
            total: Some(n),
            next_offset: None,
            exhausted: true,
            note: None,
        }
    }
    /// Examinados `n` de un total desconocido o parcial.
    pub fn partial(n: u64, note: impl Into<String>) -> Self {
        Coverage {
            status: Status::Partial,
            examined: Some(n),
            total: None,
            next_offset: None,
            exhausted: false,
            note: Some(note.into()),
        }
    }
    pub fn unknown(note: impl Into<String>) -> Self {
        Coverage {
            status: Status::Unknown,
            examined: None,
            total: None,
            next_offset: None,
            exhausted: false,
            note: Some(note.into()),
        }
    }
    /// Página `[offset, offset+shown)` de `total` elementos.
    pub fn page(offset: u64, shown: u64, total: u64) -> Self {
        let end = offset + shown;
        let exhausted = end >= total;
        Coverage {
            status: if offset == 0 && exhausted {
                Status::Complete
            } else {
                Status::Partial
            },
            examined: Some(shown),
            total: Some(total),
            next_offset: (!exhausted).then_some(end),
            exhausted,
            note: None,
        }
    }
    pub fn with_note(mut self, n: impl Into<String>) -> Self {
        self.note = Some(n.into());
        self
    }
}

/// Cobertura de relaciones (llamadas, referencias).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelationshipCoverage {
    pub callers: Status,
    pub callees: Status,
    pub references: Status,
}

impl Default for RelationshipCoverage {
    fn default() -> Self {
        RelationshipCoverage {
            callers: Status::Unknown,
            callees: Status::Unknown,
            references: Status::Unknown,
        }
    }
}

/// Perfil de análisis que produjo el resultado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisProfile {
    /// `reva-static`, `reva-artifacts`, `provider:ghidra`…
    pub name: String,
    pub version: String,
    /// Proveedor de desensamblado/decompilación usado.
    pub provider: String,
    /// SHA-256 del target (si hay uno abierto).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

impl Default for AnalysisProfile {
    fn default() -> Self {
        AnalysisProfile {
            name: "reva-static".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            provider: "reva".into(),
            target_sha256: None,
            arch: None,
            format: None,
        }
    }
}

/// Ubicación con un hecho asociado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    /// Dirección virtual (`0x…`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// Fichero (dentro de un contenedor) o ruta.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Offset en el fichero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
    pub kind: Kind,
}

impl Location {
    pub fn addr(va: u64) -> Self {
        Location {
            address: Some(format!("{va:#x}")),
            function: None,
            path: None,
            offset: None,
            fact: None,
            kind: Kind::Observed,
        }
    }
    pub fn file(path: impl Into<String>) -> Self {
        Location {
            address: None,
            function: None,
            path: Some(path.into()),
            offset: None,
            fact: None,
            kind: Kind::Observed,
        }
    }
    pub fn at_offset(off: u64) -> Self {
        Location {
            address: None,
            function: None,
            path: None,
            offset: Some(off),
            fact: None,
            kind: Kind::Observed,
        }
    }
    pub fn function(mut self, f: impl Into<String>) -> Self {
        self.function = Some(f.into());
        self
    }
    pub fn fact(mut self, f: impl Into<String>) -> Self {
        self.fact = Some(f.into());
        self
    }
    pub fn inferred(mut self) -> Self {
        self.kind = Kind::Inferred;
        self
    }
    pub fn path(mut self, p: impl Into<String>) -> Self {
        self.path = Some(p.into());
        self
    }
}

/// Algo que no se pudo determinar y por qué.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limitation {
    /// Código estable: `encrypted_text`, `unsupported_arch`, `truncated`, `provider_missing`…
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affects: Option<String>,
}

impl Limitation {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Limitation {
            code: code.into(),
            message: message.into(),
            affects: None,
        }
    }
}

/// Afirmación con su clase epistémica.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    pub statement: String,
    pub kind: Kind,
    /// Respaldo: direcciones, ficheros, offsets.
    pub support: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub evidence_id: String,
    pub schema: String,
    pub operation: String,
    pub normalized_result: Value,
    pub raw_result: Option<Value>,
    pub analysis_profile: AnalysisProfile,
    pub coverage: Coverage,
    pub locations: Vec<Location>,
    pub limitations: Vec<Limitation>,
    pub relationship_coverage: RelationshipCoverage,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub claims: Vec<Claim>,
    /// Evidencia completa de la que esta es un resumen (`detail: summary`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_evidence_id: Option<String>,
}

/// JSON canónico: claves de objeto ordenadas, sin espacios.
pub fn canonical_json(v: &Value) -> String {
    fn canon(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                let mut out = Map::new();
                for k in keys {
                    if let Some(x) = m.get(k) {
                        out.insert(k.clone(), canon(x));
                    }
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(canon).collect()),
            x => x.clone(),
        }
    }
    serde_json::to_string(&canon(v)).unwrap_or_default()
}

pub fn sha256_hex(b: &[u8]) -> String {
    let d = Sha256::digest(b);
    d.iter().map(|x| format!("{x:02x}")).collect()
}

impl Evidence {
    pub fn new(operation: &str, normalized_result: Value) -> Self {
        Evidence {
            evidence_id: String::new(),
            schema: EVIDENCE_SCHEMA.into(),
            operation: operation.into(),
            normalized_result,
            raw_result: None,
            analysis_profile: AnalysisProfile::default(),
            coverage: Coverage::unknown("cobertura no declarada"),
            locations: vec![],
            limitations: vec![],
            relationship_coverage: RelationshipCoverage::default(),
            claims: vec![],
            parent_evidence_id: None,
        }
    }
    pub fn profile(mut self, p: AnalysisProfile) -> Self {
        self.analysis_profile = p;
        self
    }
    pub fn coverage(mut self, c: Coverage) -> Self {
        self.coverage = c;
        self
    }
    pub fn raw(mut self, r: Value) -> Self {
        self.raw_result = Some(r);
        self
    }
    pub fn location(mut self, l: Location) -> Self {
        self.locations.push(l);
        self
    }
    pub fn locations(mut self, ls: impl IntoIterator<Item = Location>) -> Self {
        self.locations.extend(ls);
        self
    }
    pub fn limitation(mut self, l: Limitation) -> Self {
        self.limitations.push(l);
        self
    }
    pub fn relationships(mut self, r: RelationshipCoverage) -> Self {
        self.relationship_coverage = r;
        self
    }
    pub fn claim(mut self, statement: impl Into<String>, kind: Kind, support: Vec<String>) -> Self {
        self.claims.push(Claim {
            statement: statement.into(),
            kind,
            support,
        });
        self
    }
    pub fn parent(mut self, id: &str) -> Self {
        self.parent_evidence_id = Some(id.into());
        self
    }

    /// Contenido que define la identidad (lo que cambia el `evidence_id`).
    pub fn identity_value(&self) -> Value {
        serde_json::json!({
            "schema": self.schema,
            "operation": self.operation,
            "normalized_result": self.normalized_result,
            "analysis_profile": self.analysis_profile,
            "coverage": self.coverage,
            "locations": self.locations,
            "limitations": self.limitations,
            "relationship_coverage": self.relationship_coverage,
            "claims": self.claims,
        })
    }

    /// Calcula el identificador canónico (`ev_<24 hex>`).
    pub fn finish(mut self) -> Self {
        let d = sha256_hex(canonical_json(&self.identity_value()).as_bytes());
        self.evidence_id = format!("ev_{}", d.get(..24).unwrap_or(&d));
        self
    }

    /// Comprueba que el `evidence_id` corresponde al contenido.
    pub fn verify(&self) -> bool {
        let d = sha256_hex(canonical_json(&self.identity_value()).as_bytes());
        self.evidence_id == format!("ev_{}", d.get(..24).unwrap_or(&d))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn identity_is_canonical_and_stable() {
        let a = Evidence::new("list_strings", json!({"b": 2, "a": [1, {"y": 1, "x": 0}]}))
            .coverage(Coverage::complete(2))
            .finish();
        let b = Evidence::new("list_strings", json!({"a": [1, {"x": 0, "y": 1}], "b": 2}))
            .coverage(Coverage::complete(2))
            .finish();
        assert_eq!(a.evidence_id, b.evidence_id);
        assert!(a.evidence_id.starts_with("ev_") && a.evidence_id.len() == 27);
        assert!(a.verify());
        let mut c = a.clone();
        c.normalized_result = json!({"b": 3});
        assert!(!c.verify());
        let d = Evidence::new("list_strings", json!({"b": 2}))
            .coverage(Coverage::page(0, 1, 2))
            .finish();
        assert_ne!(a.evidence_id, d.evidence_id);
        assert_eq!(d.coverage.next_offset, Some(1));
        assert_eq!(d.coverage.status, Status::Partial);
    }
}
