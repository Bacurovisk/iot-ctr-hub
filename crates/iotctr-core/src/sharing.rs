//! Login por QR code com a conta do Smart Life / Tuya Smart.
//!
//! É o mesmo caminho que a integração oficial da Tuya para o Home Assistant
//! usa: o usuário informa o "código de usuário" do app, o programa mostra um
//! QR, o usuário escaneia pelo app do celular e confirma. Não precisa de conta
//! de desenvolvedor. A nuvem só é usada para listar os aparelhos e buscar as
//! chaves locais; o controle continua 100% pela rede local.
//!
//! Observação: a Tuya não documenta essa API para terceiros. Ela pode mudar ou
//! deixar de aceitar este cliente; por isso a importação pela conta de
//! desenvolvedor continua existindo como alternativa (ver [`crate::cloud`]).

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use aes_gcm::{
    Aes128Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use hmac::{Hmac, Mac};
use md5::{Digest as _, Md5};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::{DeviceConfig, DpInfo, Error, Result, cloud::MergeReport};

/// Cliente registrado pela Tuya para o login por QR (o mesmo do Home Assistant).
pub const CLIENT_ID: &str = "HA_3y9q4ak7g4ephrvke";
/// Esquema do app que o QR abre.
pub const SCHEMA: &str = "haauthorize";
/// Servidor que gera o QR e entrega o login.
pub const LOGIN_BASE: &str = "https://apigw.iotbing.com";

const NONCE_CHARS: &[u8] = b"ABCDEFGHJKMNPQRSTWXYZabcdefhijkmnprstwxyz2345678";

/// Login guardado entre execuções. Contém tokens: trate como senha.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub user_code: String,
    #[serde(default)]
    pub username: String,
    pub uid: String,
    /// Servidor da conta (ex.: `https://apigw.tuyaus.com`).
    pub endpoint: String,
    #[serde(default)]
    pub terminal_id: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Validade do token de acesso, em milissegundos desde 1970.
    pub expires_at_ms: i64,
}

/// Uma casa da conta.
#[derive(Debug, Clone, Serialize)]
pub struct Home {
    pub id: String,
    pub name: String,
}

/// Um aparelho como a nuvem descreve.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct SharedDevice {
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
    pub online: bool,
    #[serde(default)]
    pub sub: bool,
}

/// Resposta do servidor de login ao consultar o QR.
pub enum LoginPoll {
    /// Ainda não escaneado/confirmado.
    Waiting,
    /// Confirmado no celular.
    Done(Session),
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn http_client() -> Result<reqwest::Client> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| Error::Cloud(format!("não consegui criar o cliente HTTP: {e}")))
}

fn net_err(e: reqwest::Error) -> Error {
    Error::Cloud(format!("sem conexão com a nuvem Tuya: {e}"))
}

fn bad_resp(e: impl std::fmt::Display) -> Error {
    Error::Cloud(format!("resposta inválida da nuvem Tuya: {e}"))
}

fn server_err(resp: &Value) -> Error {
    let code = match &resp["code"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => "?".into(),
    };
    let msg = resp["msg"].as_str().unwrap_or("erro desconhecido");
    let hint = match code.as_str() {
        "USER_CODE_IS_NOT_EXIST" | "1106" | "2406" => {
            " (confira o código de usuário em Eu > Configurações > Conta e segurança > Código de usuário)"
        }
        "1010" | "1011" | "USER_SESSION_INVALID" | "1004" => {
            " (o login expirou; entre de novo pelo QR)"
        }
        _ => "",
    };
    Error::Cloud(format!("nuvem Tuya recusou ({code}): {msg}{hint}"))
}

/// Etapa 1 e 2 do login: gerar o QR e esperar a confirmação no celular.
pub struct QrLogin {
    http: reqwest::Client,
    base: String,
    user_code: String,
    /// Token do QR (vai dentro do QR code).
    pub token: String,
}

impl QrLogin {
    /// Pede um QR novo para o código de usuário do app.
    pub async fn start(user_code: &str) -> Result<QrLogin> {
        Self::start_at(LOGIN_BASE, user_code).await
    }

    #[doc(hidden)]
    pub async fn start_at(base: &str, user_code: &str) -> Result<QrLogin> {
        let user_code = user_code.trim().to_string();
        if user_code.is_empty() {
            return Err(Error::Cloud("informe o código de usuário do app".into()));
        }
        let http = http_client()?;
        let base = base.trim_end_matches('/').to_string();
        let resp: Value = http
            .post(format!("{base}/v1.0/m/life/home-assistant/qrcode/tokens"))
            .query(&[
                ("clientid", CLIENT_ID),
                ("usercode", user_code.as_str()),
                ("schema", SCHEMA),
            ])
            .send()
            .await
            .map_err(net_err)?
            .json()
            .await
            .map_err(bad_resp)?;
        if resp["success"].as_bool() != Some(true) {
            return Err(server_err(&resp));
        }
        let token = resp["result"]["qrcode"]
            .as_str()
            .ok_or_else(|| bad_resp("sem qrcode"))?
            .to_string();
        Ok(QrLogin {
            http,
            base,
            user_code,
            token,
        })
    }

    /// Texto que vai no QR code.
    pub fn qr_content(&self) -> String {
        format!("tuyaSmart--qrLogin?token={}", self.token)
    }

    /// QR code em SVG, pronto para mostrar.
    pub fn qr_svg(&self) -> Result<String> {
        qr_svg(&self.qr_content())
    }

    /// Consulta se o usuário já confirmou no celular.
    pub async fn poll(&self) -> Result<LoginPoll> {
        let resp: Value = self
            .http
            .get(format!(
                "{}/v1.0/m/life/home-assistant/qrcode/tokens/{}",
                self.base, self.token
            ))
            .query(&[
                ("clientid", CLIENT_ID),
                ("usercode", self.user_code.as_str()),
            ])
            .send()
            .await
            .map_err(net_err)?
            .json()
            .await
            .map_err(bad_resp)?;
        if resp["success"].as_bool() != Some(true) {
            // Enquanto ninguém escaneou, o servidor responde "sem sucesso".
            return Ok(LoginPoll::Waiting);
        }
        let r = &resp["result"];
        let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
        let t = resp["t"].as_i64().unwrap_or_else(now_ms);
        let expire = r["expire_time"].as_i64().unwrap_or(0);
        let session = Session {
            user_code: self.user_code.clone(),
            username: s("username"),
            uid: s("uid"),
            endpoint: s("endpoint").trim_end_matches('/').to_string(),
            terminal_id: s("terminal_id"),
            access_token: s("access_token"),
            refresh_token: s("refresh_token"),
            expires_at_ms: t + expire * 1000,
        };
        if session.access_token.is_empty() || session.endpoint.is_empty() {
            return Err(bad_resp("login sem token"));
        }
        Ok(LoginPoll::Done(session))
    }
}

/// Desenha um QR code em SVG.
pub fn qr_svg(content: &str) -> Result<String> {
    let code = qrcode::QrCode::new(content.as_bytes())
        .map_err(|e| Error::Cloud(format!("não consegui gerar o QR: {e}")))?;
    let svg = code
        .render::<qrcode::render::svg::Color<'_>>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .build();
    // Sem o cabeçalho XML, para poder ir direto no HTML.
    Ok(match svg.find("<svg") {
        Some(i) => svg[i..].to_string(),
        None => svg,
    })
}

/// Acesso à conta depois do login.
pub struct SharingClient {
    http: reqwest::Client,
    session: Session,
    changed: bool,
}

impl SharingClient {
    pub fn new(session: Session) -> Result<SharingClient> {
        Ok(SharingClient {
            http: http_client()?,
            session,
            changed: false,
        })
    }

    /// Login atual (os tokens mudam quando são renovados).
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// `true` se os tokens foram renovados e precisam ser salvos de novo.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    async fn refresh_if_needed(&mut self) -> Result<()> {
        if self.session.expires_at_ms - 60_000 > now_ms() {
            return Ok(());
        }
        let path = format!("/v1.0/m/token/{}", self.session.refresh_token);
        let (r, t) = self.raw_request("GET", &path, None, None).await?;
        let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
        let access = s("accessToken");
        if access.is_empty() {
            return Err(bad_resp("renovação sem token"));
        }
        self.session.access_token = access;
        let refresh = s("refreshToken");
        if !refresh.is_empty() {
            self.session.refresh_token = refresh;
        }
        self.session.expires_at_ms = t + r["expireTime"].as_i64().unwrap_or(0) * 1000;
        self.changed = true;
        Ok(())
    }

    async fn request(
        &mut self,
        method: &str,
        path: &str,
        params: Option<Value>,
        body: Option<Value>,
    ) -> Result<Value> {
        self.refresh_if_needed().await?;
        Ok(self.raw_request(method, path, params, body).await?.0)
    }

    /// Faz a chamada cifrada. Devolve o `result` decifrado e o horário do servidor.
    async fn raw_request(
        &self,
        method: &str,
        path: &str,
        params: Option<Value>,
        body: Option<Value>,
    ) -> Result<(Value, i64)> {
        let rid = random_uuid();
        let hash_key = hash_key(&rid, &self.session.refresh_token);
        let secret = request_secret(&rid, &hash_key);
        let enc = |v: Option<Value>| -> Result<String> {
            match v {
                Some(Value::Object(m)) if !m.is_empty() => {
                    let txt = serde_json::to_string(&Value::Object(m)).map_err(Error::Json)?;
                    encrypt(&txt, &secret, &random_nonce())
                }
                _ => Ok(String::new()),
            }
        };
        let query_enc = enc(params)?;
        let body_enc = enc(body)?;
        let t = now_ms();
        let headers = [
            ("X-appKey", CLIENT_ID.to_string()),
            ("X-requestId", rid.clone()),
            ("X-sid", String::new()),
            ("X-time", t.to_string()),
            ("X-token", self.session.access_token.clone()),
        ];
        let sign = request_sign(&hash_key, &query_enc, &body_enc, &headers);
        let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(bad_resp)?;
        let mut req = self
            .http
            .request(m, format!("{}{path}", self.session.endpoint));
        for (k, v) in &headers {
            req = req.header(*k, v);
        }
        req = req.header("X-sign", sign);
        if !query_enc.is_empty() {
            req = req.query(&[("encdata", &query_enc)]);
        }
        if !body_enc.is_empty() {
            req = req.json(&json!({ "encdata": body_enc }));
        }
        let http_resp = req.send().await.map_err(net_err)?;
        if !http_resp.status().is_success() {
            return Err(Error::Cloud(format!(
                "nuvem Tuya respondeu HTTP {}",
                http_resp.status()
            )));
        }
        let resp: Value = http_resp.json().await.map_err(bad_resp)?;
        if resp["success"].as_bool() != Some(true) {
            return Err(server_err(&resp));
        }
        let server_t = resp["t"].as_i64().unwrap_or(t);
        let result = match &resp["result"] {
            Value::String(s) => {
                let plain = decrypt(s, &secret)?;
                serde_json::from_str(&plain).unwrap_or(Value::String(plain))
            }
            other => other.clone(),
        };
        Ok((result, server_t))
    }

    /// Casas da conta.
    pub async fn homes(&mut self) -> Result<Vec<Home>> {
        let r = self
            .request("GET", "/v1.0/m/life/users/homes", None, None)
            .await?;
        Ok(r.as_array()
            .into_iter()
            .flatten()
            .map(|h| Home {
                id: match &h["ownerId"] {
                    Value::String(s) => s.clone(),
                    v => v.to_string(),
                },
                name: h["name"].as_str().unwrap_or_default().to_string(),
            })
            .collect())
    }

    /// Aparelhos de uma casa.
    pub async fn home_devices(&mut self, home_id: &str) -> Result<Vec<SharedDevice>> {
        let r = self
            .request(
                "GET",
                "/v1.0/m/life/ha/home/devices",
                Some(json!({ "homeId": home_id })),
                None,
            )
            .await?;
        serde_json::from_value(r).map_err(bad_resp)
    }

    /// Aparelhos de todas as casas da conta (sem repetidos).
    pub async fn devices(&mut self) -> Result<Vec<SharedDevice>> {
        let mut out: Vec<SharedDevice> = Vec::new();
        for h in self.homes().await? {
            for d in self.home_devices(&h.id).await? {
                if !out.iter().any(|e| e.id == d.id) {
                    out.push(d);
                }
            }
        }
        Ok(out)
    }

    /// Número, nome e tipo de cada DP do aparelho.
    pub async fn mapping(&mut self, device_id: &str) -> Result<BTreeMap<String, DpInfo>> {
        let r = self
            .request(
                "GET",
                &format!("/v1.0/m/life/devices/{device_id}/status"),
                None,
                None,
            )
            .await?;
        Ok(build_mapping(&r))
    }

    /// Lista pronta para o `devices.json` (mapeamento baixado uma vez por produto).
    pub async fn fetch_configs(&mut self) -> Result<Vec<DeviceConfig>> {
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

    /// Cenas "toque para executar" da conta (esta API não lista automações).
    pub async fn scenes(&mut self) -> Result<Vec<crate::cloud::Scene>> {
        let mut out = Vec::new();
        for h in self.homes().await? {
            let r = self
                .request(
                    "GET",
                    "/v1.0/m/scene/ha/home/scenes",
                    Some(json!({ "homeId": h.id })),
                    None,
                )
                .await?;
            out.extend(crate::cloud::parse_scenes(
                &r,
                &h.id,
                crate::cloud::SceneKind::Scene,
            ));
        }
        Ok(out)
    }

    /// Executa uma cena.
    pub async fn trigger_scene(&mut self, home_id: &str, scene_id: &str) -> Result<()> {
        self.request(
            "POST",
            "/v1.0/m/scene/ha/trigger",
            None,
            Some(json!({ "homeId": home_id, "sceneId": scene_id })),
        )
        .await
        .map(|_| ())
    }

    /// Encerra o login na nuvem (o app do celular deixa de listar este acesso).
    pub async fn logout(&mut self) -> Result<()> {
        let body = json!({
            "accessToken": self.session.access_token,
            "terminalId": self.session.terminal_id,
        });
        self.request("POST", "/v1.0/m/token/terminal/expire", None, Some(body))
            .await
            .map(|_| ())
    }
}

/// Login salvo no disco, mais o que a última sincronização trouxe.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub session: Session,
    /// Aparelhos que vieram desta conta na última sincronização. Se um deles
    /// sumir da conta (removido no celular), sai também do `devices.json`.
    #[serde(default)]
    pub synced_ids: Vec<String>,
    /// Horário da última sincronização com sucesso (ms desde 1970).
    #[serde(default)]
    pub last_sync_ms: Option<i64>,
}

impl Account {
    pub fn new(session: Session) -> Account {
        Account {
            session,
            synced_ids: Vec::new(),
            last_sync_ms: None,
        }
    }

    /// Lê o login salvo; `None` se não existe.
    pub fn load(path: impl AsRef<Path>) -> Result<Option<Account>> {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(t) => Ok(Some(serde_json::from_str(&t)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Error::Io {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let io = |source| Error::Io {
            path: path.display().to_string(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?).map_err(io)
    }

    /// Traz a lista da conta para o `devices.json`: adiciona os novos, atualiza
    /// nome, chave e mapeamento, e tira os que saíram da conta. Aparelhos
    /// adicionados de outro jeito (arquivo, conta de desenvolvedor) ficam.
    /// `lan_window`: tempo de busca na rede para achar IP/versão dos novos.
    pub async fn sync_devices(
        &mut self,
        devices_path: impl AsRef<Path>,
        lan_window: Option<std::time::Duration>,
    ) -> Result<MergeReport> {
        let mut client = SharingClient::new(self.session.clone())?;
        let fetched = client.fetch_configs().await;
        // Mesmo se a busca falhar, guarda o token que possa ter sido renovado.
        if client.take_changed() {
            self.session = client.session().clone();
        }
        let mut fresh = fetched?;
        let path = devices_path.as_ref();
        let existing = if path.is_file() {
            DeviceConfig::load(path)?
        } else {
            Vec::new()
        };
        let before = serde_json::to_string(&existing)?;
        if let Some(w) = lan_window
            && fresh.iter().any(|f| !existing.iter().any(|e| e.id == f.id))
        {
            let _ = crate::cloud::fill_from_lan(&mut fresh, w).await;
        }
        let (merged, report) = crate::cloud::merge_tracked(existing, fresh, &mut self.synced_ids);
        if serde_json::to_string(&merged)? != before {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|source| Error::Io {
                    path: dir.display().to_string(),
                    source,
                })?;
            }
            crate::cloud::save_devices(path, &merged)?;
        }
        self.last_sync_ms = Some(now_ms());
        Ok(report)
    }
}

/// Converte a resposta de `/devices/{id}/status` num mapa DP -> info.
fn build_mapping(r: &Value) -> BTreeMap<String, DpInfo> {
    let mut m = BTreeMap::new();
    for item in r["dpStatusRelationDTOS"].as_array().into_iter().flatten() {
        let dp = match &item["dpId"] {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => continue,
        };
        let Some(code) = item["statusCode"].as_str().or(item["dpCode"].as_str()) else {
            continue;
        };
        let values = match &item["valueDesc"] {
            Value::String(s) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
            Value::Null => Value::Object(Default::default()),
            v => v.clone(),
        };
        m.insert(
            dp,
            DpInfo {
                code: code.to_string(),
                kind: item["valueType"].as_str().unwrap_or_default().to_string(),
                values,
            },
        );
    }
    m
}

// ---- criptografia do protocolo (mesma do tuya-device-sharing-sdk) ----

fn random_uuid() -> String {
    let mut b: [u8; 16] = rand::rng().random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode(b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

fn random_nonce() -> String {
    let mut rng = rand::rng();
    (0..12)
        .map(|_| NONCE_CHARS[rng.random_range(0..NONCE_CHARS.len())] as char)
        .collect()
}

/// md5(rid + refresh_token) em hexadecimal.
#[doc(hidden)]
pub fn hash_key(rid: &str, refresh_token: &str) -> String {
    let mut h = Md5::new();
    h.update(rid.as_bytes());
    h.update(refresh_token.as_bytes());
    hex::encode(h.finalize())
}

/// Chave AES da requisição: 16 primeiros caracteres de HMAC-SHA256(rid, hash_key).
#[doc(hidden)]
pub fn request_secret(rid: &str, hash_key: &str) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(rid.as_bytes())
        .expect("HMAC aceita qualquer tamanho");
    mac.update(hash_key.as_bytes());
    hex::encode(mac.finalize().into_bytes())[..16].to_string()
}

/// Assinatura: HMAC-SHA256(hash_key, "k=v||k=v" + query cifrada + corpo cifrado).
#[doc(hidden)]
pub fn request_sign(
    hash_key: &str,
    query_enc: &str,
    body_enc: &str,
    headers: &[(&str, String)],
) -> String {
    let mut s = headers
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("||");
    s.push_str(query_enc);
    s.push_str(body_enc);
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(hash_key.as_bytes())
        .expect("HMAC aceita qualquer tamanho");
    mac.update(s.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// base64(nonce) + base64(cifrado || tag).
#[doc(hidden)]
pub fn encrypt(plain: &str, secret: &str, nonce: &str) -> Result<String> {
    let cipher = Aes128Gcm::new_from_slice(secret.as_bytes()).map_err(bad_resp)?;
    let n = Nonce::try_from(nonce.as_bytes()).map_err(|_| bad_resp("nonce"))?;
    let ct = cipher
        .encrypt(&n, plain.as_bytes())
        .map_err(|_| bad_resp("falha ao cifrar"))?;
    Ok(format!("{}{}", B64.encode(nonce), B64.encode(ct)))
}

/// Inverso da resposta: base64(nonce(12) || cifrado || tag).
#[doc(hidden)]
pub fn decrypt(data: &str, secret: &str) -> Result<String> {
    let raw = B64.decode(data.trim()).map_err(bad_resp)?;
    if raw.len() < 12 + 16 {
        return Err(bad_resp("resposta cifrada curta demais"));
    }
    let cipher = Aes128Gcm::new_from_slice(secret.as_bytes()).map_err(bad_resp)?;
    let n = Nonce::try_from(&raw[..12]).map_err(|_| bad_resp("nonce"))?;
    let plain = cipher
        .decrypt(&n, &raw[12..])
        .map_err(|_| bad_resp("não consegui decifrar"))?;
    String::from_utf8(plain).map_err(bad_resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Valores gerados com o código Python do tuya-device-sharing-sdk
    // (hashlib/hmac/cryptography), com rid e nonce fixos.
    const RID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const REFRESH: &str = "refresh-abc123";

    #[test]
    fn matches_python_sdk() {
        let hk = hash_key(RID, REFRESH);
        assert_eq!(hk, "e9e6bed4c001a61b0efa59c5595e6519");
        let secret = request_secret(RID, &hk);
        assert_eq!(secret, "4c8098e32a7ef8e9");
        let enc = encrypt(r#"{"homeId":"123"}"#, &secret, "ABCDEFGHJKMN").unwrap();
        assert_eq!(
            enc,
            "QUJDREVGR0hKS01O3aQYFYIItfrRVMdOJWcBg7lDIUNboM7BkV6iWX2T0HY="
        );
        let headers = [
            ("X-appKey", CLIENT_ID.to_string()),
            ("X-requestId", RID.to_string()),
            ("X-sid", String::new()),
            ("X-time", "1700000000000".to_string()),
            ("X-token", "acc-tok".to_string()),
        ];
        assert_eq!(
            request_sign(&hk, &enc, "", &headers),
            "b8450cecf652292f31e9134543cde9a040587ba404e680b41d3953caeb5b7cb1"
        );
    }

    #[test]
    fn uuid_and_nonce_shape() {
        let u = random_uuid();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        let n = random_nonce();
        assert_eq!(n.len(), 12);
        assert!(n.bytes().all(|c| NONCE_CHARS.contains(&c)));
    }

    #[test]
    fn roundtrip() {
        let hk = hash_key(RID, REFRESH);
        let secret = request_secret(RID, &hk);
        assert_eq!(secret.len(), 16);
        let enc = encrypt(r#"{"homeId":"123"}"#, &secret, "ABCDEFGHJKMN").unwrap();
        // A resposta do servidor é base64(nonce || cifrado); a requisição usa
        // base64(nonce) + base64(cifrado). Converte para testar o decifrar.
        let nonce_b64 = B64.encode("ABCDEFGHJKMN");
        let ct = B64.decode(&enc[nonce_b64.len()..]).unwrap();
        let mut joined = b"ABCDEFGHJKMN".to_vec();
        joined.extend(ct);
        assert_eq!(
            decrypt(&B64.encode(joined), &secret).unwrap(),
            r#"{"homeId":"123"}"#
        );
    }

    #[test]
    fn mapping_from_status() {
        let r = json!({"productKey":"p","dpStatusRelationDTOS":[
            {"dpId":1,"statusCode":"switch_1","valueType":"Boolean","valueDesc":"{}","supportLocal":true},
            {"dpId":9,"statusCode":"countdown_1","valueType":"Integer","valueDesc":"{\"min\":0,\"max\":86400}","supportLocal":true}
        ]});
        let m = build_mapping(&r);
        assert_eq!(m["1"].code, "switch_1");
        assert_eq!(m["1"].kind, "Boolean");
        assert_eq!(m["9"].values["max"], 86400);
    }
}
