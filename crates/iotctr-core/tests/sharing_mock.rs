//! Testa o login por QR contra um servidor falso em 127.0.0.1: geração do QR,
//! espera pela confirmação, renovação do token, requisições cifradas e
//! assinadas, casas, aparelhos e mapeamento dos DPs.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use iotctr_core::sharing::{
    Account, CLIENT_ID, LoginPoll, QrLogin, Session, SharingClient, decrypt, encrypt, hash_key,
    request_secret, request_sign,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const OLD_REFRESH: &str = "refresh-old";
const NEW_REFRESH: &str = "refresh-new";

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 1 {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(if b[i] == b'+' { b' ' } else { b[i] });
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// Cifra como o servidor: base64(nonce || cifrado || tag).
fn server_encrypt(v: &Value, secret: &str) -> String {
    let nonce = "ABCDEFGHJKMN";
    let enc = encrypt(&v.to_string(), secret, nonce).unwrap();
    let ct = B64.decode(&enc[B64.encode(nonce).len()..]).unwrap();
    let mut joined = nonce.as_bytes().to_vec();
    joined.extend(ct);
    B64.encode(joined)
}

struct Req {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Req {
    fn header(&self, name: &str) -> String {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
}

async fn read_req(sock: &mut tokio::net::TcpStream) -> Req {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = sock.read(&mut tmp).await.unwrap();
        buf.extend_from_slice(&tmp[..n]);
        let txt = String::from_utf8_lossy(&buf).to_string();
        if let Some(pos) = txt.find("\r\n\r\n") {
            let len: usize = txt[..pos]
                .lines()
                .find_map(|l| {
                    l.to_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap())
                })
                .unwrap_or(0);
            if buf.len() >= pos + 4 + len || n == 0 {
                let head = &txt[..pos];
                let mut lines = head.lines();
                let first: Vec<&str> = lines.next().unwrap().split_whitespace().collect();
                let (path, query) = first[1].split_once('?').unwrap_or((first[1], ""));
                return Req {
                    method: first[0].into(),
                    path: path.into(),
                    query: query.into(),
                    headers: lines
                        .filter_map(|l| l.split_once(':'))
                        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                        .collect(),
                    body: txt[pos + 4..].to_string(),
                };
            }
        }
    }
}

fn handle(req: &Req, polls: &AtomicUsize, endpoint: &str, lamp_gone: bool) -> Value {
    // Login por QR: sem criptografia.
    if req.path == "/v1.0/m/life/home-assistant/qrcode/tokens" {
        assert_eq!(req.method, "POST");
        assert!(req.query.contains(&format!("clientid={CLIENT_ID}")));
        if req.query.contains("usercode=errado") {
            return json!({"success": false, "code": "USER_CODE_IS_NOT_EXIST", "msg": "user code not exist"});
        }
        return json!({"success": true, "result": {"qrcode": "qr-tok-1"}});
    }
    if req.path == "/v1.0/m/life/home-assistant/qrcode/tokens/qr-tok-1" {
        if polls.fetch_add(1, Ordering::SeqCst) == 0 {
            return json!({"success": false, "code": 1, "msg": "not scanned"});
        }
        return json!({"success": true, "t": 1_000_000, "result": {
            "uid": "u1", "username": "fulano", "endpoint": endpoint, "terminal_id": "term1",
            "access_token": "acc-old", "refresh_token": OLD_REFRESH,
            // já vencido: obriga a renovar antes da 1ª chamada
            "expire_time": 1
        }});
    }

    // Demais: cifradas e assinadas.
    let rid = req.header("X-requestId");
    let token = req.header("X-token");
    let refresh = if token == "acc-new" {
        NEW_REFRESH
    } else {
        OLD_REFRESH
    };
    let hk = hash_key(&rid, refresh);
    let secret = request_secret(&rid, &hk);
    let query_enc = req
        .query
        .strip_prefix("encdata=")
        .map(pct_decode)
        .unwrap_or_default();
    let body_enc = if req.body.is_empty() {
        String::new()
    } else {
        let v: Value = serde_json::from_str(&req.body).unwrap();
        v["encdata"].as_str().unwrap().to_string()
    };
    let headers: Vec<(&str, String)> = ["X-appKey", "X-requestId", "X-sid", "X-time", "X-token"]
        .iter()
        .map(|k| (*k, req.header(k)))
        .collect();
    let expected = request_sign(&hk, &query_enc, &body_enc, &headers);
    assert_eq!(req.header("X-sign"), expected, "assinatura de {}", req.path);
    assert_eq!(req.header("X-appKey"), CLIENT_ID);

    // Decifra o que veio (a requisição usa base64(nonce)+base64(cifrado)).
    let open = |enc: &str| -> Value {
        if enc.is_empty() {
            return Value::Null;
        }
        let nonce = B64.decode(&enc[..16]).unwrap();
        let mut joined = nonce;
        joined.extend(B64.decode(&enc[16..]).unwrap());
        serde_json::from_str(&decrypt(&B64.encode(joined), &secret).unwrap()).unwrap()
    };
    let params = open(&query_enc);
    let body = open(&body_enc);

    let result = if req.path == format!("/v1.0/m/token/{OLD_REFRESH}") {
        json!({"accessToken": "acc-new", "refreshToken": NEW_REFRESH, "expireTime": 7200, "uid": "u1"})
    } else {
        assert_eq!(token, "acc-new", "usou o token renovado em {}", req.path);
        match req.path.as_str() {
            "/v1.0/m/life/users/homes" => {
                json!([{"ownerId": 111, "name": "Casa"}, {"ownerId": "222", "name": "Praia"}])
            }
            "/v1.0/m/life/ha/home/devices" => match params["homeId"].as_str().unwrap() {
                "111" => json!([
                    {"id": "dev1", "name": "Chave ON/OFF", "local_key": "k111", "product_id": "p1", "product_name": "Mini modulo", "sub": false, "online": true},
                    {"id": "dev1b", "name": "Chave 2", "local_key": "k222", "product_id": "p1", "sub": false},
                    {"id": "sub1", "name": "Sensor", "local_key": "k999", "product_id": "p9", "sub": true}
                ]),
                "222" if lamp_gone => json!([]),
                "222" => json!([
                    {"id": "dev2", "name": "Lâmpada", "local_key": "k333", "product_id": "p2", "sub": false},
                    {"id": "dev1", "name": "Chave ON/OFF", "local_key": "k111", "product_id": "p1", "sub": false}
                ]),
                h => panic!("casa inesperada {h}"),
            },
            p if p.starts_with("/v1.0/m/life/devices/") => {
                let id = p.split('/').nth(5).unwrap();
                let (dp, code) = if id == "dev2" {
                    (20, "switch_led")
                } else {
                    (1, "switch_1")
                };
                json!({"productKey": "p", "dpStatusRelationDTOS": [
                    {"dpId": dp, "statusCode": code, "valueType": "Boolean", "valueDesc": "{}", "supportLocal": true}
                ]})
            }
            "/v1.0/m/token/terminal/expire" => {
                assert_eq!(req.method, "POST");
                assert_eq!(body["terminalId"], "term1");
                assert_eq!(body["accessToken"], "acc-new");
                json!(true)
            }
            p => panic!("rota inesperada {p}"),
        }
    };
    json!({"success": true, "t": now_ms(), "result": server_encrypt(&result, &secret)})
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

type Log = Arc<std::sync::Mutex<Vec<String>>>;

async fn start_server() -> (String, Log, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let polls = Arc::new(AtomicUsize::new(0));
    let gone = Arc::new(AtomicBool::new(false));
    let (b, l, g) = (base.clone(), log.clone(), gone.clone());
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (b, l, polls, g) = (b.clone(), l.clone(), polls.clone(), g.clone());
            tokio::spawn(async move {
                let req = read_req(&mut sock).await;
                l.lock().unwrap().push(req.path.clone());
                let body = handle(&req, &polls, &b, g.load(Ordering::SeqCst)).to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            });
        }
    });
    (base, log, gone)
}

#[tokio::test]
async fn qr_login_and_import() {
    let (base, log, _) = start_server().await;

    let login = QrLogin::start_at(&base, " codigo-ok ").await.unwrap();
    assert_eq!(login.qr_content(), "tuyaSmart--qrLogin?token=qr-tok-1");
    assert!(login.qr_svg().unwrap().starts_with("<svg"));

    assert!(matches!(login.poll().await.unwrap(), LoginPoll::Waiting));
    let LoginPoll::Done(session) = login.poll().await.unwrap() else {
        panic!("deveria ter entrado");
    };
    assert_eq!(session.user_code, "codigo-ok");
    assert_eq!(session.username, "fulano");
    assert_eq!(session.endpoint, base);

    // Sessão salva e lida de novo (como o app faz entre execuções).
    let saved = serde_json::to_string(&session).unwrap();
    let session: Session = serde_json::from_str(&saved).unwrap();

    let mut client = SharingClient::new(session).unwrap();
    let configs = client.fetch_configs().await.unwrap();
    assert!(client.take_changed(), "token renovado precisa ser salvo");
    assert_eq!(client.session().refresh_token, NEW_REFRESH);
    let left = client.session().expires_at_ms - now_ms();
    assert!((7_100_000..=7_200_000).contains(&left), "{left}");

    let ids: Vec<&str> = configs.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(
        ids,
        ["dev1", "dev1b", "dev2"],
        "sem sub-aparelho e sem repetidos"
    );
    assert_eq!(configs[0].key, "k111");
    assert_eq!(configs[0].product_name.as_deref(), Some("Mini modulo"));
    assert_eq!(configs[1].switch_dp(), "1");
    assert_eq!(configs[2].switch_dp(), "20");

    // Mapeamento baixado uma vez por produto.
    let maps = log
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.starts_with("/v1.0/m/life/devices/"))
        .count();
    assert_eq!(maps, 2);

    client.logout().await.unwrap();
}

#[tokio::test]
async fn wrong_user_code_is_explained() {
    let (base, _, _) = start_server().await;
    let err = QrLogin::start_at(&base, "errado").await.err().unwrap();
    let msg = err.to_string();
    assert!(msg.contains("código de usuário"), "{msg}");
}

async fn logged_in(base: &str) -> Session {
    let login = QrLogin::start_at(base, "codigo-ok").await.unwrap();
    loop {
        if let LoginPoll::Done(s) = login.poll().await.unwrap() {
            return s;
        }
    }
}

#[tokio::test]
async fn account_sync_follows_the_phone() {
    let (base, _, lamp_gone) = start_server().await;
    let dir = std::env::temp_dir().join(format!("iotctr-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let devices = dir.join("devices.json");
    let account_path = dir.join("conta.json");
    std::fs::create_dir_all(&dir).unwrap();
    // Um aparelho que o usuário colocou à mão: nunca deve sumir.
    std::fs::write(
        &devices,
        r#"[{"name":"Manual","id":"man1","key":"kmmmmmmmmmmmmmmm","ip":"192.168.0.9"}]"#,
    )
    .unwrap();

    let mut acc = Account::new(logged_in(&base).await);
    let rep = acc.sync_devices(&devices, None).await.unwrap();
    assert_eq!(rep.added, ["Chave ON/OFF", "Chave 2", "Lâmpada"]);
    assert_eq!(rep.kept, ["Manual"]);
    assert!(rep.removed.is_empty());
    assert!(rep.changed());
    assert_eq!(acc.session.refresh_token, NEW_REFRESH);
    acc.save(&account_path).unwrap();

    // De novo, sem mudanças: nada a recarregar.
    let mut acc = Account::load(&account_path).unwrap().unwrap();
    let rep = acc.sync_devices(&devices, None).await.unwrap();
    assert!(!rep.changed(), "{rep:?}");

    // Lâmpada removida no celular: sai da lista; o manual fica.
    lamp_gone.store(true, Ordering::SeqCst);
    let rep = acc.sync_devices(&devices, None).await.unwrap();
    assert_eq!(rep.removed, ["Lâmpada"]);
    assert_eq!(rep.kept, ["Manual"]);
    let ids: Vec<String> = iotctr_core::DeviceConfig::load(&devices)
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, ["man1", "dev1", "dev1b"]);
    assert!(acc.last_sync_ms.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
