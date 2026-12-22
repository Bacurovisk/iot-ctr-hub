//! Testa o cliente da nuvem contra um servidor HTTP falso em 127.0.0.1:
//! login, assinatura nos cabeçalhos, paginação, chave via lista por usuário,
//! mapeamento por produto e erros explicados.

use iotctr_core::cloud::{TuyaCloud, sign};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const ID: &str = "testclientid";
const SECRET: &str = "testsecret";

fn route(path: &str) -> Value {
    if path.starts_with("/v1.0/token") {
        return json!({"success": true, "result": {"access_token": "tok123", "expire_time": 7200}});
    }
    if path.starts_with("/v1.0/iot-01/associated-users/devices") {
        if path.contains("last_row_key=page2") {
            return json!({"success": true, "result": {"has_more": false, "devices": [
                {"id": "dev2", "name": "Lâmpada", "local_key": "", "product_id": "p2", "product_name": "Lâmpada RGB", "uid": "u1", "sub": false}
            ]}});
        }
        return json!({"success": true, "result": {"has_more": true, "last_row_key": "page2", "devices": [
            {"id": "dev1", "name": "Chave ON/OFF", "local_key": "k111111111111111", "product_id": "p1", "product_name": "Mini modulo", "uid": "u1", "sub": false},
            {"id": "dev1b", "name": "Chave 2", "local_key": "k222222222222222", "product_id": "p1", "uid": "u1", "sub": false}
        ]}});
    }
    if path.starts_with("/v1.3/iot-03/devices") {
        return json!({"success": true, "result": {"list": [{"id": "dev2", "local_key": "k333333333333333"}]}});
    }
    if path.starts_with("/v1.1/devices/") {
        let id = path.split('/').nth(3).unwrap();
        return json!({"success": true, "result": {"status": [
            {"code": if id == "dev2" { "switch_led" } else { "switch_1" }, "dp_id": if id == "dev2" { 20 } else { 1 }, "type": "Boolean", "values": "{}"}
        ]}});
    }
    json!({"success": false, "code": 1108, "msg": "uri path invalid"})
}

async fn server(
    listener: TcpListener,
    check_sign: bool,
    log: tokio::sync::mpsc::UnboundedSender<String>,
) {
    loop {
        let (mut sock, _) = listener.accept().await.unwrap();
        let log = log.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap().to_string();
            let header = |name: &str| {
                req.lines()
                    .find(|l| l.to_lowercase().starts_with(&format!("{name}:")))
                    .map(|l| l.split_once(':').unwrap().1.trim().to_string())
                    .unwrap_or_default()
            };
            let body = if check_sign {
                let t: u128 = header("t").parse().unwrap();
                let tok = header("access_token");
                let token = (!tok.is_empty()).then_some(tok.as_str());
                let expected = sign(ID, SECRET, token, t, "GET", "", &path);
                if header("sign") != expected || header("client_id") != ID {
                    json!({"success": false, "code": 1004, "msg": "sign invalid"})
                } else {
                    route(&path)
                }
            } else {
                json!({"success": false, "code": 28841105, "msg": "No permissions"})
            };
            let _ = log.send(path);
            let b = body.to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
                b.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
    }
}

#[tokio::test]
async fn fetches_devices_keys_and_mappings() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(server(listener, true, tx));

    let cloud = TuyaCloud::connect_url(&base, ID, SECRET).await.unwrap();
    let devs = cloud.fetch_configs().await.unwrap();
    assert_eq!(devs.len(), 3);
    let d1 = devs.iter().find(|d| d.id == "dev1").unwrap();
    assert_eq!(d1.key, "k111111111111111");
    assert_eq!(d1.product_name.as_deref(), Some("Mini modulo"));
    assert_eq!(d1.switch_dp(), "1");
    let d2 = devs.iter().find(|d| d.id == "dev2").unwrap();
    assert_eq!(
        d2.key, "k333333333333333",
        "chave veio da lista por usuário"
    );
    assert_eq!(d2.switch_dp(), "20");

    let mut paths = Vec::new();
    while let Ok(p) = rx.try_recv() {
        paths.push(p);
    }
    let spec_calls = paths
        .iter()
        .filter(|p| p.starts_with("/v1.1/devices/"))
        .count();
    assert_eq!(
        spec_calls, 2,
        "um download de mapeamento por produto: {paths:?}"
    );
    assert!(
        paths
            .iter()
            .any(|p| p == "/v1.3/iot-03/devices?page_size=75&source_id=u1&source_type=tuyaUser")
    );
}

#[tokio::test]
async fn explains_permission_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(server(listener, false, tx));
    let err = TuyaCloud::connect_url(&base, ID, SECRET)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("IoT Core"), "{err}");
}

/// Sem servidor, o erro diz o motivo real, e não só "error sending request".
#[tokio::test]
async fn network_failure_shows_the_cause() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    drop(l);
    let e = TuyaCloud::connect_url(&base, ID, SECRET)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("sem conexão com a nuvem Tuya"), "{e}");
    assert!(e.contains("não consegui conectar"), "{e}");
    assert!(e.contains('['), "{e}");
    println!("{e}");
}

/// Se o servidor volta em seguida, a segunda tentativa resolve sozinha.
#[tokio::test]
async fn retries_once_when_it_could_not_connect() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        server(TcpListener::bind(addr).await.unwrap(), true, tx).await;
    });
    TuyaCloud::connect_url(&format!("http://{addr}"), ID, SECRET)
        .await
        .unwrap();
}
