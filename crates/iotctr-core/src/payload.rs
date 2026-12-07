use serde_json::{Map, Value};

/// Extrai o mapa de DPs de um payload Tuya.
///
/// Versões 3.1–3.3 mandam `{"dps": {...}}`; 3.4/3.5 costumam mandar
/// `{"data": {"dps": {...}}}`. Retorna `None` se não houver DPs (ex.: heartbeat).
pub fn extract_dps(payload: &[u8]) -> Option<Map<String, Value>> {
    let v: Value = serde_json::from_slice(payload).ok()?;
    let dps = v
        .get("dps")
        .or_else(|| v.get("data").and_then(|d| d.get("dps")))?;
    dps.as_object().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v33_payload() {
        let d = extract_dps(br#"{"devId":"x","dps":{"1":true,"7":0}}"#).unwrap();
        assert_eq!(d["1"], Value::Bool(true));
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn v34_payload() {
        let d = extract_dps(br#"{"data":{"dps":{"1":false}},"protocol":4,"t":1}"#).unwrap();
        assert_eq!(d["1"], Value::Bool(false));
    }

    #[test]
    fn ignores_non_dps() {
        assert!(extract_dps(b"").is_none());
        assert!(extract_dps(b"json obj data unvalid").is_none());
        assert!(extract_dps(br#"{"t":1}"#).is_none());
    }
}
