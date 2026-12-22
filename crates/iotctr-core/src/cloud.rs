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

/// Transforma uma falha de rede em texto com o motivo real. O `Display` do
/// reqwest só diz "error sending request for url"; a causa fica nas fontes.
pub(crate) fn net_err(e: reqwest::Error) -> Error {
    let mut chain = Vec::new();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        chain.push(s.to_string());
        src = s.source();
    }
    let all = chain.join(": ").to_lowercase();
    let hint = if e.is_timeout() {
        "o servidor demorou demais para responder"
    } else if all.contains("dns") {
        "não consegui achar o endereço do servidor (DNS)"
    } else if all.contains("certificate") || all.contains("tls") {
        "falha na conexão segura (TLS); antivírus ou relógio do PC podem causar isso"
    } else if e.is_connect() {
        "não consegui conectar ao servidor"
    } else {
        "a conexão foi interrompida"
    };
    let detail = chain.pop().map(|c| format!(" [{c}]")).unwrap_or_default();
    Error::Cloud(format!("sem conexão com a nuvem Tuya: {hint}{detail}"))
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
            .connect_timeout(std::time::Duration::from_secs(8))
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
        self.call("GET", path, query, None, with_token).await
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
        with_token: bool,
    ) -> Result<Value> {
        let pq = path_with_query(path, query);
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let token = with_token.then_some(self.token.as_str());
        let body_txt = body.map(Value::to_string).unwrap_or_default();
        let sig = sign(
            &self.client_id,
            &self.secret,
            token,
            t,
            method,
            &body_txt,
            &pq,
        );
        let m = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|e| Error::Cloud(format!("método HTTP inválido: {e}")))?;
        let mut req = self
            .http
            .request(m, format!("{}{pq}", self.base))
            .header("client_id", &self.client_id)
            .header("sign", sig)
            .header("t", t.to_string())
            .header("sign_method", "HMAC-SHA256");
        if let Some(tok) = token {
            req = req.header("access_token", tok);
        }
        if body.is_some() {
            req = req
                .header("Content-Type", "application/json")
                .body(body_txt);
        }
        // Se nem conectou, o comando não chegou lá: repetir uma vez é seguro.
        let again = req.try_clone();
        let sent = match (req.send().await, again) {
            (Err(e), Some(again)) if e.is_connect() => {
                log::warn!("{}; tentando de novo", net_err(e));
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                again.send().await
            }
            (r, _) => r,
        };
        let resp: Value = sent
            .map_err(net_err)?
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
                category: (!d.category.is_empty()).then_some(d.category),
                mapping,
            });
        }
        Ok(out)
    }
}

impl TuyaCloud {
    /// Casas (ids) das contas de app vinculadas ao projeto.
    pub async fn home_ids(&self) -> Result<Vec<String>> {
        let mut uids: Vec<String> = self.devices().await?.into_iter().map(|d| d.uid).collect();
        uids.retain(|u| !u.is_empty());
        uids.sort();
        uids.dedup();
        let mut homes = Vec::new();
        for uid in uids {
            let r = self
                .request(&format!("/v1.0/users/{uid}/homes"), &[], true)
                .await?;
            for h in r.as_array().into_iter().flatten() {
                if let Some(id) = id_of(&h["home_id"])
                    && !homes.contains(&id)
                {
                    homes.push(id);
                }
            }
        }
        Ok(homes)
    }

    /// Cenas ("toque para executar") e automações criadas no app do celular.
    pub async fn scenes(&self) -> Result<Vec<Scene>> {
        let mut out = Vec::new();
        for home in self.home_ids().await? {
            let r = self
                .request(&format!("/v1.0/homes/{home}/scenes"), &[], true)
                .await?;
            out.extend(parse_scenes(&r, &home, SceneKind::Scene));
            let r = self
                .request(&format!("/v1.0/homes/{home}/automations"), &[], true)
                .await?;
            out.extend(parse_scenes(&r, &home, SceneKind::Automation));
        }
        Ok(out)
    }

    /// Executa uma cena "toque para executar".
    pub async fn trigger_scene(&self, home_id: &str, scene_id: &str) -> Result<()> {
        self.call(
            "POST",
            &format!("/v1.0/homes/{home_id}/scenes/{scene_id}/trigger"),
            &[],
            None,
            true,
        )
        .await
        .map(|_| ())
    }

    /// Ativa ou pausa uma automação.
    pub async fn set_automation(&self, home_id: &str, id: &str, enabled: bool) -> Result<()> {
        let action = if enabled { "enable" } else { "disable" };
        self.call(
            "PUT",
            &format!("/v1.0/homes/{home_id}/automations/{id}/actions/{action}"),
            &[],
            None,
            true,
        )
        .await
        .map(|_| ())
    }
}

impl TuyaCloud {
    /// Controles cadastrados num controle universal infravermelho (IR) e as teclas de cada um.
    pub async fn ir_remotes(&self, infrared_id: &str) -> Result<Vec<IrRemote>> {
        let r = self
            .request(&format!("/v1.0/infrareds/{infrared_id}/remotes"), &[], true)
            .await?;
        let mut out = Vec::new();
        for it in r.as_array().into_iter().flatten() {
            let Some(remote_id) = id_of(&it["remote_id"]) else {
                continue;
            };
            let category_id = id_of(&it["category_id"]).unwrap_or_default();
            let air_conditioner = category_id == "5";
            // Controles "DIY" (teclas aprendidas no app) só funcionam reenviando o
            // código aprendido; os de marca usam as teclas padrão.
            let learned = if air_conditioner {
                Vec::new()
            } else {
                self.request(
                    &format!("/v2.0/infrareds/{infrared_id}/remotes/{remote_id}/learning-codes"),
                    &[],
                    true,
                )
                .await
                .map(|r| parse_learned(&r))
                .unwrap_or_default()
            };
            let keys = if air_conditioner || !learned.is_empty() {
                learned
            } else {
                match self
                    .request(
                        &format!("/v1.0/infrareds/{infrared_id}/remotes/{remote_id}/keys"),
                        &[],
                        true,
                    )
                    .await
                {
                    Ok(k) => parse_ir_keys(&k),
                    Err(e) => {
                        log::warn!("teclas do controle {remote_id}: {e}");
                        Vec::new()
                    }
                }
            };
            out.push(IrRemote {
                name: it["remote_name"].as_str().unwrap_or_default().to_string(),
                remote_id,
                category_id,
                air_conditioner,
                keys,
            });
        }
        Ok(out)
    }

    /// Aperta uma tecla de um controle (TV, TV box, ventilador...): reenvia o
    /// código aprendido, se a tecla tiver um, ou manda a tecla padrão da marca.
    pub async fn ir_send(
        &self,
        infrared_id: &str,
        remote_id: &str,
        category_id: &str,
        key: &IrKey,
    ) -> Result<()> {
        let base = format!("/v2.0/infrareds/{infrared_id}/remotes/{remote_id}");
        if let Some(code) = &key.code {
            return self
                .call(
                    "POST",
                    &format!("{base}/learning-codes"),
                    &[],
                    Some(&serde_json::json!({ "code": code })),
                    true,
                )
                .await
                .map(|_| ());
        }
        let body = serde_json::json!({
            "category_id": category_id.parse::<i64>().unwrap_or_default(),
            "key_id": key.key_id.unwrap_or_default(),
            "key": key.key,
        });
        match self
            .call("POST", &format!("{base}/command"), &[], Some(&body), true)
            .await
        {
            Ok(_) => Ok(()),
            // API antiga, para controles que a nova não aceita.
            Err(e) => self
                .call(
                    "POST",
                    &format!("/v1.0/infrareds/{infrared_id}/remotes/{remote_id}/command"),
                    &[],
                    Some(&serde_json::json!({ "key": key.key })),
                    true,
                )
                .await
                .map(|_| ())
                .map_err(|_| e),
        }
    }

    /// Manda um comando para um controle de ar-condicionado
    /// (`code`: "power" 0/1, "temp" 16-30, "mode" 0-4, "wind" 0-3).
    pub async fn ir_ac(
        &self,
        infrared_id: &str,
        remote_id: &str,
        code: &str,
        value: i64,
    ) -> Result<()> {
        self.call(
            "POST",
            &format!("/v2.0/infrareds/{infrared_id}/air-conditioners/{remote_id}/command"),
            &[],
            Some(&serde_json::json!({ "code": code, "value": value })),
            true,
        )
        .await
        .map(|_| ())
    }
}

impl TuyaCloud {
    /// Estado atual de todos os DPs do aparelho segundo a nuvem (inclui os que
    /// o aparelho não manda pela rede local, como a programação do alimentador).
    pub async fn device_status(&self, device_id: &str) -> Result<Vec<(String, Value)>> {
        let r = self
            .request(&format!("/v1.0/devices/{device_id}/status"), &[], true)
            .await?;
        Ok(r.as_array()
            .into_iter()
            .flatten()
            .filter_map(|it| Some((it["code"].as_str()?.to_string(), it["value"].clone())))
            .collect())
    }

    /// Histórico de valores reportados (mais novos primeiro), entre `start_ms` e `end_ms`.
    pub async fn report_logs(
        &self,
        device_id: &str,
        codes: &[&str],
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<ReportLog>> {
        let q = [
            ("codes", codes.join(",")),
            ("start_time", start_ms.to_string()),
            ("end_time", end_ms.to_string()),
            ("size", "50".to_string()),
        ];
        let r = match self
            .request(
                &format!("/v2.0/cloud/thing/{device_id}/report-logs"),
                &q,
                true,
            )
            .await
        {
            Ok(r) => r,
            // API antiga de logs (type 7 = valor reportado pelo aparelho).
            Err(e) => {
                let mut q = q.to_vec();
                q.push(("type", "7".to_string()));
                self.request(&format!("/v1.0/devices/{device_id}/logs"), &q, true)
                    .await
                    .map_err(|_| e)?
            }
        };
        Ok(parse_report_logs(&r))
    }
}

/// Um valor reportado pelo aparelho, com o horário (ms desde 1970).
#[derive(Debug, Clone, Serialize)]
pub struct ReportLog {
    pub code: String,
    pub value: String,
    pub event_time: i64,
}

fn parse_report_logs(r: &Value) -> Vec<ReportLog> {
    let mut v: Vec<ReportLog> = r["logs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| {
            Some(ReportLog {
                code: l["code"].as_str()?.to_string(),
                value: match &l["value"] {
                    Value::String(s) => s.clone(),
                    Value::Null => return None,
                    other => other.to_string(),
                },
                event_time: l["event_time"].as_i64()?,
            })
        })
        .collect();
    v.sort_by_key(|l| std::cmp::Reverse(l.event_time));
    v
}

/// Um controle cadastrado no controle universal IR.
#[derive(Debug, Clone, Serialize)]
pub struct IrRemote {
    pub remote_id: String,
    pub name: String,
    pub category_id: String,
    /// Ar-condicionado usa comandos próprios (liga, temperatura...), não teclas.
    pub air_conditioner: bool,
    pub keys: Vec<IrKey>,
}

/// Uma tecla de um controle IR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IrKey {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub key_id: Option<i64>,
    /// Código aprendido (controles DIY): é ele que é reenviado.
    #[serde(default)]
    pub code: Option<String>,
}

fn parse_ir_keys(r: &Value) -> Vec<IrKey> {
    r["key_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| {
            let key = k["key"].as_str()?.to_string();
            let name = k["key_name"].as_str().unwrap_or(&key).to_string();
            Some(IrKey {
                key,
                name,
                key_id: k["key_id"].as_i64(),
                code: None,
            })
        })
        .collect()
}

/// Teclas aprendidas: lista com `key_name` e `code` (às vezes dentro de `codes`).
fn parse_learned(r: &Value) -> Vec<IrKey> {
    let list = match r {
        Value::Array(a) => a.as_slice(),
        _ => r["codes"].as_array().map(Vec::as_slice).unwrap_or_default(),
    };
    list.iter()
        .filter_map(|k| {
            let code = k["code"].as_str().filter(|c| !c.is_empty())?.to_string();
            let name = k["key_name"]
                .as_str()
                .or(k["key"].as_str())
                .unwrap_or("Tecla")
                .to_string();
            Some(IrKey {
                key: k["key"].as_str().unwrap_or(&name).to_string(),
                name,
                key_id: k["key_id"].as_i64(),
                code: Some(code),
            })
        })
        .collect()
}

/// Tipo de regra do app do celular.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneKind {
    /// "Toque para executar": roda quando alguém manda.
    Scene,
    /// Roda sozinha (horário, sensor, estado de aparelho...).
    Automation,
}

/// Uma cena ou automação criada no app Smart Life / Tuya Smart.
#[derive(Debug, Clone, Serialize)]
pub struct Scene {
    pub id: String,
    pub home_id: String,
    pub name: String,
    pub kind: SceneKind,
    pub enabled: bool,
}

/// Id que a nuvem às vezes manda como número, às vezes como texto.
pub(crate) fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Lê uma lista de cenas/automações aceitando os nomes de campo das duas APIs.
pub(crate) fn parse_scenes(r: &Value, home_id: &str, kind: SceneKind) -> Vec<Scene> {
    let list = match r {
        Value::Array(a) => a.as_slice(),
        _ => r["list"].as_array().map(Vec::as_slice).unwrap_or_default(),
    };
    list.iter()
        .filter_map(|it| {
            let id = ["scene_id", "automation_id", "sceneId", "id", "rule_id"]
                .iter()
                .find_map(|k| id_of(&it[*k]))?;
            Some(Scene {
                id,
                home_id: home_id.to_string(),
                name: it["name"].as_str().unwrap_or_default().to_string(),
                kind,
                enabled: match &it["enabled"] {
                    Value::Bool(b) => *b,
                    _ => it["status"]
                        .as_str()
                        .map(|s| s != "disable" && s != "0")
                        .unwrap_or(true),
                },
            })
        })
        .collect()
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
                if f.category.is_some() {
                    e.category = f.category;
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

/// Como [`merge`], mas também tira da lista os aparelhos que vieram desta
/// conta antes (`synced_ids`) e sumiram dela agora (removidos no celular).
/// Atualiza `synced_ids`. Lista vazia pode ser falha da nuvem: não apaga nada.
pub fn merge_tracked(
    existing: Vec<DeviceConfig>,
    fresh: Vec<DeviceConfig>,
    synced_ids: &mut Vec<String>,
) -> (Vec<DeviceConfig>, MergeReport) {
    let fresh_ids: Vec<String> = fresh.iter().map(|d| d.id.clone()).collect();
    let (mut merged, mut report) = merge(existing, fresh);
    if !fresh_ids.is_empty() {
        let gone = |d: &DeviceConfig| synced_ids.contains(&d.id) && !fresh_ids.contains(&d.id);
        report.removed = merged
            .iter()
            .filter(|d| gone(d))
            .map(|d| d.display_name().to_string())
            .collect();
        merged.retain(|d| !gone(d));
        report.kept.retain(|n| !report.removed.contains(n));
        *synced_ids = fresh_ids;
    }
    (merged, report)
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

    #[test]
    fn report_logs_newest_first() {
        let l = parse_report_logs(&json!({"logs": [
            {"code": "feed_report", "value": "1", "event_time": 1000},
            {"code": "feed_report", "value": 2, "event_time": 3000},
            {"code": "feed_report", "event_time": 2000}
        ]}));
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].value.as_str(), l[0].event_time), ("2", 3000));
    }

    #[test]
    fn ir_keys() {
        let k = parse_ir_keys(&json!({"key_list": [
            {"key": "Power", "key_id": 1, "key_name": "Liga", "standard_key": true},
            {"key": "VolumeUp", "key_id": 2, "standard_key": true},
            {"key_id": 3}
        ]}));
        assert_eq!(k.len(), 2);
        assert_eq!((k[0].key.as_str(), k[0].name.as_str()), ("Power", "Liga"));
        assert_eq!(k[1].name, "VolumeUp");
        assert_eq!(k[0].key_id, Some(1));
        let l = parse_learned(&json!([
            {"key_name": "Nebula", "code": "abc123", "key": "k1", "id": 9},
            {"key_name": "Vazio", "code": ""}
        ]));
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].name.as_str(), l[0].code.as_deref()),
            ("Nebula", Some("abc123"))
        );
    }

    #[test]
    fn scenes_from_both_apis() {
        let v1 = json!([{"scene_id": "s1", "name": "Boa noite", "enabled": true},
                        {"automation_id": "a1", "name": "Pôr do sol", "enabled": false}]);
        let s = parse_scenes(&v1, "h1", SceneKind::Scene);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].id.as_str(), s[0].enabled), ("s1", true));
        assert_eq!((s[1].id.as_str(), s[1].enabled), ("a1", false));
        let ha = json!({"list": [{"id": 77, "name": "Sair", "status": "disable"}]});
        let s = parse_scenes(&ha, "h1", SceneKind::Automation);
        assert_eq!((s[0].id.as_str(), s[0].enabled), ("77", false));
    }

    #[test]
    fn tracked_merge_removes_only_what_left_the_account() {
        let mut synced = vec!["a".to_string(), "b".to_string()];
        let (out, rep) = merge_tracked(
            vec![
                dev("a", "A", "k"),
                dev("b", "B", "k"),
                dev("z", "Manual", "k"),
            ],
            vec![dev("a", "A", "k")],
            &mut synced,
        );
        assert_eq!(rep.removed, ["B"]);
        assert_eq!(out.len(), 2);
        assert_eq!(synced, ["a"]);
        // Lista vazia (falha da nuvem) não apaga nada.
        let (out, rep) = merge_tracked(out, vec![], &mut synced);
        assert_eq!(out.len(), 2);
        assert!(rep.removed.is_empty());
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
            category: None,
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
