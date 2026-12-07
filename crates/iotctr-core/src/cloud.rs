//! Busca os aparelhos e as chaves locais na nuvem Tuya (Tuya IoT Platform).
//!
//! Usa o projeto de nuvem do próprio usuário (Access ID e Access Secret) e
//! enxerga os aparelhos das contas vinculadas a ele: Smart Life, Tuya Smart
//! e qualquer outro app da Tuya que o portal aceite vincular. A nuvem só é
//! usada para obter as chaves; o controle continua 100% local.

use std::{
    collections::{BTreeMap, HashMap},
    time::{SystemTime, UNIX_EPOCH},
};

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{DeviceConfig, DpInfo, Error, Result};

/// Data center do projeto (o mesmo escolhido no portal da Tuya).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Region {
    /// Western America (o padrão no Brasil).
    Us,
    /// Eastern America.
    UsEast,
    /// Central Europe.
    Eu,
    /// Western Europe.
    EuWest,
    India,
    Singapore,
    China,
}

impl Region {
    pub const ALL: [Region; 7] = [
        Region::Us,
        Region::UsEast,
        Region::Eu,
        Region::EuWest,
        Region::India,
        Region::Singapore,
        Region::China,
    ];

    pub fn host(self) -> &'static str {
        match self {
            Region::Us => "openapi.tuyaus.com",
            Region::UsEast => "openapi-ueaz.tuyaus.com",
            Region::Eu => "openapi.tuyaeu.com",
            Region::EuWest => "openapi-weaz.tuyaeu.com",
            Region::India => "openapi.tuyain.com",
            Region::Singapore => "openapi-sg.iotbing.com",
            Region::China => "openapi.tuyacn.com",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Region::Us => "Western America",
            Region::UsEast => "Eastern America",
            Region::Eu => "Central Europe",
            Region::EuWest => "Western Europe",
            Region::India => "India",
            Region::Singapore => "Singapore",
            Region::China => "China",
        }
    }

    /// Aceita "us", "us-east", "eu"... (os mesmos nomes do tinytuya também).
    pub fn parse(s: &str) -> Option<Region> {
        Some(match s.to_lowercase().as_str() {
            "us" | "az" | "western-america" => Region::Us,
            "us-east" | "us-e" | "ue" | "eastern-america" => Region::UsEast,
            "eu" => Region::Eu,
            "eu-west" | "eu-w" | "we" => Region::EuWest,
            "in" | "india" => Region::India,
            "sg" | "singapore" => Region::Singapore,
            "cn" | "china" => Region::China,
            _ => return None,
        })
    }
}

/// Monta a assinatura HMAC-SHA256 exigida pela API da Tuya.
///
/// `path_and_query` é o caminho com a query já em ordem alfabética, sem
/// codificação (ex.: `/v1.0/token?grant_type=1`).
pub fn sign(
    client_id: &str,
    secret: &str,
    token: Option<&str>,
    t_ms: u128,
    method: &str,
    body: &str,
    path_and_query: &str,
) -> String {
    let body_hash = hex::encode(Sha256::digest(body.as_bytes()));
    let string_to_sign = format!("{method}\n{body_hash}\n\n{path_and_query}");
    let payload = format!("{client_id}{}{t_ms}{string_to_sign}", token.unwrap_or(""));
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC aceita qualquer chave");
    mac.update(payload.as_bytes());
    hex::encode_upper(mac.finalize().into_bytes())
}

/// Monta `caminho?a=1&b=2` com as chaves em ordem alfabética (exigido pela assinatura).
fn path_with_query(path: &str, query: &[(&str, String)]) -> String {
    if query.is_empty() {
        return path.to_string();
    }
    let mut q: Vec<_> = query.to_vec();
    q.sort_by(|a, b| a.0.cmp(b.0));
    let qs: Vec<String> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{path}?{}", qs.join("&"))
}

/// Explica os erros mais comuns da API em português.
fn explain(code: i64, msg: &str) -> String {
    let hint = match code {
        1004 => "Access Secret errado ou relógio do PC fora de hora",
        1005 | 2009 => "Access ID errado",
        1010 | 1011 => "sessão expirada, tente de novo",
        1106 => "sem permissão para esse aparelho",
        1114 => "região (data center) diferente da do projeto",
        28841105 | 28841101 => {
            "o projeto não tem o serviço IoT Core autorizado (portal > Service API) ou o teste gratuito expirou"
        }
        _ => "",
    };
    if hint.is_empty() {
        format!("nuvem Tuya: {msg} (código {code})")
    } else {
        format!("nuvem Tuya: {hint} ({msg}, código {code})")
    }
}

/// Sessão com a nuvem Tuya.
pub struct TuyaCloud {
    http: reqwest::Client,
    base: String,
    client_id: String,
    secret: String,
    token: String,
}

/// Um aparelho como a nuvem descreve.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct CloudDevice {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub local_key: String,
    #[serde(default)]
    pub product_id: String,
    #[serde(default)]
    pub product_name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub sub: bool,
}

impl TuyaCloud {
    /// Entra na nuvem com as credenciais do projeto.
    pub async fn connect(region: Region, client_id: &str, secret: &str) -> Result<TuyaCloud> {
        Self::connect_url(&format!("https://{}", region.host()), client_id, secret).await
    }

    /// Como [`connect`](Self::connect), mas com outro endereço base (usado nos testes).
    #[doc(hidden)]
    pub async fn connect_url(base: &str, client_id: &str, secret: &str) -> Result<TuyaCloud> {
        // reqwest usa rustls; instala o provedor de criptografia (ok se já instalado).
        // `ring` compila sem CMake/NASM no Windows; a ausência de algoritmos
        // pós-quânticos não importa para a API da Tuya.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| Error::Cloud(format!("não consegui criar o cliente HTTP: {e}")))?;
        let mut c = TuyaCloud {
            http,
            base: base.trim_end_matches('/').to_string(),
            client_id: client_id.trim().to_string(),
            secret: secret.trim().to_string(),
            token: String::new(),
        };
        let r = c
            .request("/v1.0/token", &[("grant_type", "1".into())], false)
            .await?;
        c.token = r["access_token"]
            .as_str()
            .ok_or_else(|| Error::Cloud("resposta de login sem token".into()))?
            .to_string();
        Ok(c)
    }

    async fn request(
        &self,
        path: &str,
        query: &[(&str, String)],
        with_token: bool,
    ) -> Result<Value> {
        let pq = path_with_query(path, query);
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let token = with_token.then_some(self.token.as_str());
        let sig = sign(&self.client_id, &self.secret, token, t, "GET", "", &pq);
        let mut req = self
            .http
            .get(format!("{}{pq}", self.base))
            .header("client_id", &self.client_id)
            .header("sign", sig)
            .header("t", t.to_string())
            .header("sign_method", "HMAC-SHA256");
        if let Some(tok) = token {
            req = req.header("access_token", tok);
        }
        let resp: Value = req
            .send()
            .await
            .map_err(|e| Error::Cloud(format!("sem conexão com a nuvem Tuya: {e}")))?
            .json()
            .await
            .map_err(|e| Error::Cloud(format!("resposta inválida da nuvem Tuya: {e}")))?;
        if resp["success"].as_bool() != Some(true) {
            let code = resp["code"].as_i64().unwrap_or(-1);
            let msg = resp["msg"].as_str().unwrap_or("erro desconhecido");
            return Err(Error::Cloud(explain(code, msg)));
        }
        Ok(resp["result"].clone())
    }

    /// Todos os aparelhos das contas de app vinculadas ao projeto, com a chave local.
    pub async fn devices(&self) -> Result<Vec<CloudDevice>> {
        let mut out: Vec<CloudDevice> = Vec::new();
        let mut last_row_key: Option<String> = None;
        for _ in 0..50 {
            let mut q = vec![("size", "50".to_string())];
            if let Some(k) = &last_row_key {
                q.push(("last_row_key", k.clone()));
            }
            let r = self
                .request("/v1.0/iot-01/associated-users/devices", &q, true)
                .await?;
            let page: Vec<CloudDevice> =
                serde_json::from_value(r["devices"].clone()).unwrap_or_default();
            out.extend(page);
            last_row_key = r["last_row_key"].as_str().map(str::to_string);
            if r["has_more"].as_bool() != Some(true) || last_row_key.is_none() {
                break;
            }
        }
        // A lista por usuário às vezes traz a chave quando a geral não traz.
        let uids: Vec<String> = {
            let mut u: Vec<String> = out
                .iter()
                .map(|d| d.uid.clone())
                .filter(|u| !u.is_empty())
                .collect();
            u.sort();
            u.dedup();
            u
        };
        for uid in uids {
            if !out.iter().any(|d| d.uid == uid && d.local_key.is_empty()) {
                continue;
            }
            let q = [
                ("page_size", "75".to_string()),
                ("source_type", "tuyaUser".into()),
                ("source_id", uid.clone()),
            ];
            if let Ok(r) = self.request("/v1.3/iot-03/devices", &q, true).await {
                let list: Vec<CloudDevice> =
                    serde_json::from_value(r["list"].clone()).unwrap_or_default();
                for d in list {
                    if let Some(e) = out
                        .iter_mut()
                        .find(|e| e.id == d.id && e.local_key.is_empty())
                    {
                        e.local_key = d.local_key;
                    }
                }
            }
        }
        Ok(out)
    }

    /// Nome e tipo de cada DP de um aparelho.
    pub async fn mapping(&self, device_id: &str) -> Result<BTreeMap<String, DpInfo>> {
        let r = self
            .request(
                &format!("/v1.1/devices/{device_id}/specifications"),
                &[],
                true,
            )
            .await?;
        Ok(build_mapping(&r))
    }

    /// Lista pronta para o `devices.json` (com mapeamento, um download por produto).
    pub async fn fetch_configs(&self) -> Result<Vec<DeviceConfig>> {
        let devs = self.devices().await?;
        let mut by_product: HashMap<String, BTreeMap<String, DpInfo>> = HashMap::new();
        let mut out = Vec::new();
        for d in devs
            .into_iter()
            .filter(|d| !d.sub && !d.local_key.is_empty())
        {
            let mapping = match by_product.get(&d.product_id) {
                Some(m) => m.clone(),
                None => {
                    let m = self.mapping(&d.id).await.unwrap_or_default();
                    by_product.insert(d.product_id.clone(), m.clone());
                    m
                }
            };
            out.push(DeviceConfig {
                name: d.name,
                id: d.id,
                key: d.local_key,
                ip: None,
                version: None,
                port: None,
                product_name: (!d.product_name.is_empty()).then_some(d.product_name),
                mapping,
            });
        }
        Ok(out)
    }
}

/// Junta `status` e `functions` da resposta de especificações num mapa DP -> info.
fn build_mapping(spec: &Value) -> BTreeMap<String, DpInfo> {
    let mut m = BTreeMap::new();
    for part in ["status", "functions"] {
        for item in spec[part].as_array().into_iter().flatten() {
            let Some(code) = item["code"].as_str() else {
                continue;
            };
            let dp = match &item["dp_id"] {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => continue,
            };
            if m.contains_key(&dp) {
                continue;
            }
            let kind = item["type"].as_str().unwrap_or_default().to_string();
            // `values` vem como texto JSON; se não for JSON, guarda o texto.
            let values = match &item["values"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
                v => v.clone(),
            };
            m.insert(
                dp,
                DpInfo {
                    code: code.to_string(),
                    kind,
                    values,
                },
            );
        }
    }
    m
}

/// O que mudou ao juntar a lista da nuvem com o `devices.json` atual.
#[derive(Debug, Clone, Default, Serialize)]
pub struct MergeReport {
    pub added: Vec<String>,
    pub key_changed: Vec<String>,
    pub unchanged: Vec<String>,
    /// Aparelhos do arquivo que a nuvem não listou (mantidos).
    pub kept: Vec<String>,
    /// Aparelhos tirados da lista porque saíram da conta (login por QR).
    pub removed: Vec<String>,
}

impl MergeReport {
    /// `true` se a lista de aparelhos mudou de um jeito que o app precisa recarregar.
    pub fn changed(&self) -> bool {
        !self.added.is_empty() || !self.key_changed.is_empty() || !self.removed.is_empty()
    }
}

/// Junta aparelhos vindos da nuvem com os já conhecidos: atualiza chave, nome e
/// mapeamento; mantém IP, versão e porta descobertos; não apaga ninguém.
pub fn merge(
    existing: Vec<DeviceConfig>,
    fresh: Vec<DeviceConfig>,
) -> (Vec<DeviceConfig>, MergeReport) {
    let mut report = MergeReport::default();
    let mut out = existing;
    let fresh_ids: Vec<String> = fresh.iter().map(|d| d.id.clone()).collect();
    for f in fresh {
        match out.iter_mut().find(|e| e.id == f.id) {
            Some(e) => {
                if e.key != f.key {
                    report.key_changed.push(f.name.clone());
                } else {
                    report.unchanged.push(f.name.clone());
                }
                e.key = f.key;
                e.name = f.name;
                if f.product_name.is_some() {
                    e.product_name = f.product_name;
                }
                if !f.mapping.is_empty() {
                    e.mapping = f.mapping;
                }
            }
            None => {
                report.added.push(f.name.clone());
                out.push(f);
            }
        }
    }
    report.kept = out
        .iter()
        .filter(|d| !fresh_ids.contains(&d.id))
        .map(|d| d.display_name().to_string())
        .collect();
    (out, report)
}

/// Grava a lista de aparelhos (formato compatível com o tinytuya).
pub fn save_devices(path: impl AsRef<std::path::Path>, devices: &[DeviceConfig]) -> Result<()> {
    let path = path.as_ref();
    let txt = serde_json::to_string_pretty(devices)?;
    std::fs::write(path, txt).map_err(|source| Error::Io {
        path: path.display().to_string(),
        source,
    })
}

/// Preenche IP e versão procurando os aparelhos na rede local.
pub async fn fill_from_lan(
    devices: &mut [DeviceConfig],
    window: std::time::Duration,
) -> Result<usize> {
    let found = crate::scan(window).await?;
    let mut n = 0;
    for d in devices.iter_mut() {
        if let Some(f) = found.iter().find(|f| f.id == d.id) {
            d.ip = Some(f.ip.to_string());
            if let Some(v) = f.version {
                d.version = Some(v.as_str().to_string());
            }
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signature_matches_reference() {
        // Valores gerados com o algoritmo do tinytuya (Python hmac/hashlib).
        let s = sign(
            "abc123",
            "s3cr3t",
            None,
            1_700_000_000_000,
            "GET",
            "",
            "/v1.0/token?grant_type=1",
        );
        assert_eq!(
            s,
            "FE0035154634C25E59D44C315441C3FB3987DE2EAC9B22D33D9B4616AF4C9FFC"
        );
    }

    #[test]
    fn query_sorted_for_signing() {
        let pq = path_with_query(
            "/v1.3/iot-03/devices",
            &[
                ("source_type", "tuyaUser".into()),
                ("page_size", "75".into()),
                ("source_id", "az1".into()),
            ],
        );
        assert_eq!(
            pq,
            "/v1.3/iot-03/devices?page_size=75&source_id=az1&source_type=tuyaUser"
        );
    }

    #[test]
    fn regions() {
        assert_eq!(Region::parse("us"), Some(Region::Us));
        assert_eq!(Region::parse("UE"), Some(Region::UsEast));
        assert_eq!(Region::parse("xx"), None);
        assert_eq!(Region::Us.host(), "openapi.tuyaus.com");
    }

    #[test]
    fn mapping_from_specifications() {
        let spec = json!({
            "category": "kg",
            "functions": [{"code": "switch_1", "dp_id": 1, "type": "Boolean", "values": "{}"},
                          {"code": "countdown_1", "dp_id": 7, "type": "Integer", "values": "{\"unit\":\"s\",\"min\":0,\"max\":86400}"}],
            "status": [{"code": "switch_1", "dp_id": 1, "type": "Boolean", "values": "{}"},
                       {"code": "relay_status", "dp_id": 14, "type": "Enum", "values": "{\"range\":[\"power_off\",\"power_on\",\"last\"]}"}]
        });
        let m = build_mapping(&spec);
        assert_eq!(m.len(), 3);
        assert_eq!(m["1"].code, "switch_1");
        assert_eq!(m["7"].values["max"], json!(86400));
        assert_eq!(m["14"].kind, "Enum");
    }

    fn dev(id: &str, name: &str, key: &str) -> DeviceConfig {
        DeviceConfig {
            name: name.into(),
            id: id.into(),
            key: key.into(),
            ip: None,
            version: None,
            port: None,
            product_name: None,
            mapping: BTreeMap::new(),
        }
    }

    #[test]
    fn merge_keeps_lan_info_and_reports() {
        let mut a = dev("a", "Chave", "old0000000000000");
        a.ip = Some("192.168.0.10".into());
        a.version = Some("3.4".into());
        let local_only = dev("z", "Manual", "zzzzzzzzzzzzzzzz");
        let (out, rep) = merge(
            vec![a, local_only],
            vec![
                dev("a", "Chave Sala", "new0000000000000"),
                dev("b", "Lâmpada", "bbbbbbbbbbbbbbbb"),
            ],
        );
        assert_eq!(out.len(), 3);
        let a = out.iter().find(|d| d.id == "a").unwrap();
        assert_eq!(a.key, "new0000000000000");
        assert_eq!(a.name, "Chave Sala");
        assert_eq!(a.ip.as_deref(), Some("192.168.0.10"));
        assert_eq!(a.version.as_deref(), Some("3.4"));
        assert_eq!(rep.added, ["Lâmpada"]);
        assert_eq!(rep.key_changed, ["Chave Sala"]);
        assert_eq!(rep.kept, ["Manual"]);
    }
}
