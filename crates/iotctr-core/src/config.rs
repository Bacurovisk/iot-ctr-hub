use std::{collections::BTreeMap, path::Path};

use rustuya::tokio::Version;
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Um dispositivo, no mesmo formato do `devices.json` gerado pelo
/// `python -m tinytuya wizard`. Campos extras do arquivo são ignorados.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    #[serde(default)]
    pub name: String,
    pub id: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_version"
    )]
    pub version: Option<String>,
    /// Porta TCP (padrão 6668; só muda em testes ou setups especiais).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    /// Categoria Tuya ("kg" interruptor, "cz" tomada, "cwwsq" alimentador de pet...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Nome e tipo de cada DP (data point), ex.: "1" -> switch_1 Boolean.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mapping: BTreeMap<String, DpInfo>,
}

/// Descrição de um DP vinda da nuvem Tuya.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpInfo {
    pub code: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub values: serde_json::Value,
}

/// O tinytuya grava a versão às vezes como texto ("3.4"), às vezes como número (3.4).
fn de_version<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    Ok(match Option::<serde_json::Value>::deserialize(d)? {
        Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

/// Códigos Tuya mais comuns para o liga/desliga principal.
const SWITCH_CODES: &[&str] = &[
    "switch_1",
    "switch",
    "switch_led",
    "switch_led_1",
    "switch_on",
];

impl DeviceConfig {
    /// Lê uma lista de dispositivos de um arquivo JSON.
    pub fn load(path: impl AsRef<Path>) -> Result<Vec<DeviceConfig>> {
        let path = path.as_ref();
        let txt = std::fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::parse(&txt)
    }

    /// Interpreta o conteúdo de um `devices.json`.
    pub fn parse(json: &str) -> Result<Vec<DeviceConfig>> {
        Ok(serde_json::from_str(json)?)
    }

    /// Nome para exibir (o id se o nome estiver vazio).
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    /// IP fixo, se o arquivo tiver um válido.
    pub fn address(&self) -> Option<&str> {
        self.ip
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "0.0.0.0")
    }

    /// Versão do protocolo, se conhecida.
    pub fn protocol_version(&self) -> Option<Version> {
        match self.version.as_deref()? {
            "3.1" => Some(Version::V3_1),
            "3.2" => Some(Version::V3_2),
            "3.3" => Some(Version::V3_3),
            "3.4" => Some(Version::V3_4),
            "3.5" => Some(Version::V3_5),
            _ => None,
        }
    }

    /// DP do liga/desliga principal: pelo mapeamento, ou "1" se não houver.
    pub fn switch_dp(&self) -> String {
        SWITCH_CODES
            .iter()
            .find_map(|code| self.mapping.iter().find(|(_, info)| info.code == *code))
            .map(|(dp, _)| dp.clone())
            .unwrap_or_else(|| "1".to_string())
    }

    /// `true` se o aparelho tem um liga/desliga principal. Sem mapeamento
    /// (arquivo antigo do tinytuya), decide pela categoria; sem ela, supõe que sim.
    pub fn has_switch(&self) -> bool {
        if !self.mapping.is_empty() {
            return self.mapping.values().any(|i| {
                SWITCH_CODES.contains(&i.code.as_str())
                    || (i.code.starts_with("switch_") && i.kind.eq_ignore_ascii_case("boolean"))
            });
        }
        !matches!(
            self.category.as_deref(),
            Some(
                "cwwsq"
                    | "wnykq"
                    | "infrared_ac"
                    | "qt"
                    | "wk"
                    | "wsdcg"
                    | "mcs"
                    | "pir"
                    | "ywbj"
                    | "rqbj"
                    | "sj"
                    | "sp"
            )
        )
    }

    /// Resolve um DP informado pelo número ("1") ou pelo código ("switch_1").
    pub fn resolve_dp(&self, dp_or_code: &str) -> String {
        self.mapping
            .iter()
            .find(|(_, info)| info.code == dp_or_code)
            .map(|(dp, _)| dp.clone())
            .unwrap_or_else(|| dp_or_code.to_string())
    }

    /// Código legível de um DP ("switch_1"), se o mapeamento tiver.
    pub fn dp_code(&self, dp: &str) -> Option<&str> {
        self.mapping.get(dp).map(|i| i.code.as_str())
    }
}

/// Acha um dispositivo por id, nome exato (sem diferenciar maiúsculas) ou parte do nome.
pub(crate) fn find_index(devs: &[DeviceConfig], query: &str) -> Option<usize> {
    let q = query.to_lowercase();
    devs.iter()
        .position(|d| d.id == query || d.name.to_lowercase() == q)
        .or_else(|| devs.iter().position(|d| d.name.to_lowercase().contains(&q)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"name": "Chave ON/OFF", "id": "eb11aaaaaaaaaaaaaaaaaa", "key": "0123456789abcdef",
       "mac": "e4:ae:e4:00:00:00", "category": "kg", "ip": "192.168.0.10", "version": "3.4",
       "mapping": {
         "1": {"code": "switch_1", "type": "Boolean", "values": {}},
         "7": {"code": "countdown_1", "type": "Integer", "values": {"min": 0, "max": 86400}}
       }},
      {"name": "Lâmpada Sala", "id": "eb22bbbbbbbbbbbbbbbbbb", "key": "fedcba9876543210", "ip": "", "version": 3.3,
       "mapping": {"20": {"code": "switch_led", "type": "Boolean", "values": {}}}},
      {"name": "", "id": "eb33cccccccccccccccccc", "key": "aaaaaaaaaaaaaaaa"}
    ]"#;

    #[test]
    fn parses_tinytuya_file() {
        let d = DeviceConfig::parse(SAMPLE).unwrap();
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].address(), Some("192.168.0.10"));
        assert_eq!(d[0].protocol_version(), Some(Version::V3_4));
        assert_eq!(d[1].address(), None);
        assert_eq!(d[1].protocol_version(), Some(Version::V3_3));
        assert_eq!(d[2].protocol_version(), None);
        assert_eq!(d[2].display_name(), "eb33cccccccccccccccccc");
    }

    #[test]
    fn finds_switch_dp() {
        let d = DeviceConfig::parse(SAMPLE).unwrap();
        assert_eq!(d[0].switch_dp(), "1");
        assert_eq!(d[1].switch_dp(), "20");
        assert_eq!(d[2].switch_dp(), "1");
        assert_eq!(d[0].resolve_dp("countdown_1"), "7");
        assert_eq!(d[0].resolve_dp("7"), "7");
    }

    #[test]
    fn knows_what_has_a_switch() {
        let d = DeviceConfig::parse(SAMPLE).unwrap();
        assert!(d[0].has_switch());
        assert!(d[1].has_switch());
        assert!(
            d[2].has_switch(),
            "sem mapeamento nem categoria: supõe que sim"
        );
        let feeder = DeviceConfig::parse(
            r#"[{"id": "f", "key": "k", "category": "cwwsq",
                 "mapping": {"3": {"code": "manual_feed", "type": "Integer", "values": {"min": 1, "max": 12}},
                             "15": {"code": "feed_report", "type": "Integer", "values": {}}}}]"#,
        )
        .unwrap();
        assert!(!feeder[0].has_switch());
        let mut no_map = feeder[0].clone();
        no_map.mapping.clear();
        assert!(
            !no_map.has_switch(),
            "categoria de alimentador não tem liga/desliga"
        );
    }

    #[test]
    fn finds_by_name() {
        let d = DeviceConfig::parse(SAMPLE).unwrap();
        assert_eq!(find_index(&d, "chave"), Some(0));
        assert_eq!(find_index(&d, "LÂMPADA SALA"), Some(1));
        assert_eq!(find_index(&d, "eb33cccccccccccccccccc"), Some(2));
        assert_eq!(find_index(&d, "cozinha"), None);
    }
}
