//! Testa o Hub de ponta a ponta contra um aparelho Tuya v3.3 simulado em
//! 127.0.0.1: status inicial, ligar/desligar com confirmação, toggle, eventos
//! e um botão físico apertado no aparelho (push espontâneo).

use std::time::Duration;

use iotctr_core::{DeviceConfig, Hub, HubEvent, HubOptions};
use rustuya_core::{CommandType, crypto::TuyaCipher, frame};
use serde_json::{Map, Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

const KEY: &[u8; 16] = b"0123456789abcdef";
const ID: &str = "eb11aaaaaaaaaaaaaaaaaa";

fn pack(cmd: CommandType, json: &Value) -> Vec<u8> {
    let cipher = TuyaCipher::new(KEY).unwrap();
    let mut body = 0u32.to_be_bytes().to_vec(); // retcode 0
    body.extend(cipher.ecb_encrypt(json.to_string().as_bytes()).unwrap());
    frame::pack_55aa(0, cmd as u32, &body, frame::Integrity::Crc32)
}

fn unpack(raw: &[u8]) -> (u32, Value) {
    let f = frame::unpack_55aa(raw, frame::Integrity::Crc32).unwrap();
    let mut body = &f.body[..];
    if body.starts_with(b"3.3") {
        body = &body[15..]; // cabeçalho de versão dos comandos de controle
    }
    let json = if body.is_empty() {
        Value::Null
    } else {
        let plain = TuyaCipher::new(KEY).unwrap().ecb_decrypt(body).unwrap();
        serde_json::from_slice(&plain).unwrap_or(Value::Null)
    };
    (f.cmd, json)
}

/// Aparelho falso: responde consultas, aplica comandos e aceita "apertos de botão"
/// vindos do teste pelo canal `press`.
async fn fake_device(listener: TcpListener, mut press: mpsc::Receiver<Value>) {
    let (mut sock, _): (TcpStream, _) = listener.accept().await.unwrap();
    let mut dps: Map<String, Value> = json!({"1": false, "7": 0}).as_object().unwrap().clone();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        tokio::select! {
            Some(change) = press.recv() => {
                for (k, v) in change.as_object().unwrap() { dps.insert(k.clone(), v.clone()); }
                sock.write_all(&pack(CommandType::Status, &json!({"dps": change}))).await.unwrap();
            }
            n = sock.read(&mut chunk) => {
                let n = n.unwrap();
                if n == 0 { return; }
                buf.extend_from_slice(&chunk[..n]);
                while let Ok(Some(h)) = frame::peek_header(&buf) {
                    if buf.len() < h.frame_len { break; }
                    let raw: Vec<u8> = buf.drain(..h.frame_len).collect();
                    let (cmd, req) = unpack(&raw);
                    let reply = match cmd {
                        c if c == CommandType::DpQuery as u32 => Some(pack(CommandType::DpQuery, &json!({"dps": dps}))),
                        c if c == CommandType::Control as u32 => {
                            let set = req["dps"].as_object().cloned().unwrap_or_default();
                            for (k, v) in &set { dps.insert(k.clone(), v.clone()); }
                            Some(pack(CommandType::Status, &json!({"dps": set})))
                        }
                        c if c == CommandType::HeartBeat as u32 => {
                            Some(frame::pack_55aa(0, cmd, &0u32.to_be_bytes(), frame::Integrity::Crc32))
                        }
                        _ => None,
                    };
                    if let Some(r) = reply { sock.write_all(&r).await.unwrap(); }
                }
            }
        }
    }
}

#[tokio::test]
async fn hub_controls_fake_device() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (press_tx, press_rx) = mpsc::channel(4);
    tokio::spawn(fake_device(listener, press_rx));

    let cfg = DeviceConfig::parse(&format!(
        r#"[{{"name": "Chave ON/OFF", "id": "{ID}", "key": "0123456789abcdef",
             "ip": "127.0.0.1", "port": {port}, "version": "3.3",
             "mapping": {{"1": {{"code": "switch_1", "type": "Boolean", "values": {{}}}}}}}}]"#
    ))
    .unwrap();
    let hub = Hub::start(cfg).unwrap();
    let mut events = hub.subscribe();

    // Status inicial
    let snap = hub
        .wait_device("chave", Duration::from_secs(5))
        .await
        .unwrap();
    assert!(snap.connected);
    assert_eq!(snap.is_on(), Some(false));
    assert_eq!(snap.dps["7"], json!(0));

    // Ligar e desligar com confirmação
    assert!(hub.turn_on("chave").await.unwrap());
    assert_eq!(hub.device("chave").unwrap().is_on(), Some(true));
    assert!(hub.turn_off("Chave ON/OFF").await.unwrap());
    assert_eq!(hub.device(ID).unwrap().is_on(), Some(false));

    // Toggle e set por código
    assert!(hub.toggle("chave", None).await.unwrap());
    assert!(
        hub.set("chave", "7", json!(60), Duration::from_secs(3))
            .await
            .unwrap()
    );
    assert_eq!(hub.device("chave").unwrap().dps["7"], json!(60));

    // Botão físico apertado: o Hub precisa avisar sozinho
    while events.try_recv().is_ok() {}
    press_tx.send(json!({"1": false})).await.unwrap();
    let ev = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(HubEvent::Changed { changes, .. }) = events.recv().await {
                return changes;
            }
        }
    })
    .await
    .expect("evento do botão não chegou");
    assert_eq!(ev["1"], json!(false));
    assert_eq!(hub.device("chave").unwrap().is_on(), Some(false));

    // Rotina executada na hora: liga a chave e reporta erro do aparelho que não existe
    let r: iotctr_core::routines::Routine = serde_json::from_value(json!({
        "id": "t", "name": "Teste", "trigger": {"type": "time", "at": "00:00"},
        "actions": [{"device": "chave", "do": "on"}, {"device": "cozinha", "do": "off"}]
    }))
    .unwrap();
    let run = iotctr_core::routines::run_actions(&hub, &r).await;
    assert_eq!(hub.device("chave").unwrap().is_on(), Some(true));
    assert_eq!(run.errors.len(), 1, "{:?}", run.errors);
    assert!(run.errors[0].contains("cozinha"));

    // Erros amigáveis
    assert!(matches!(
        hub.device("cozinha"),
        Err(iotctr_core::Error::UnknownDevice(_))
    ));

    // Lista nova com o Hub rodando: renomeia sem reconectar, acrescenta um
    // aparelho (que fica offline) e muda a ordem.
    let mut renamed = hub.config(ID).unwrap();
    renamed.name = "Chave Sala".into();
    let mut extra = renamed.clone();
    extra.id = "eb99zzzzzzzzzzzzzzzzzz".into();
    extra.name = "Outro".into();
    extra.port = Some(1);
    hub.reload(vec![extra.clone(), renamed]).await.unwrap();
    let names: Vec<String> = hub.devices().into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["Outro", "Chave Sala"]);
    let snap = hub.device("chave sala").unwrap();
    assert!(snap.connected, "renomear não pode derrubar a conexão");
    assert_eq!(snap.is_on(), Some(true));
    assert!(hub.turn_off("chave sala").await.unwrap());

    // Tirar da lista desconecta.
    hub.reload(vec![extra]).await.unwrap();
    assert!(hub.device("chave").is_err());
    assert_eq!(hub.devices().len(), 1);

    hub.shutdown().await;
}

/// Uma queda curta aparece como "reconectando", com motivo e contagem; só vira
/// offline se passar da tolerância.
#[tokio::test]
async fn short_drop_is_reconnecting_before_offline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_press, press_rx) = mpsc::channel(4);
    let device = tokio::spawn(fake_device(listener, press_rx));
    let cfg = DeviceConfig::parse(&format!(
        r#"[{{"name": "Ração", "id": "{ID}", "key": "0123456789abcdef",
             "ip": "127.0.0.1", "port": {port}, "version": "3.3"}}]"#
    ))
    .unwrap();
    iotctr_core::capture_socket_errors();
    let options = HubOptions {
        grace: Duration::from_secs(3),
        drop_log: None,
    };
    let hub = Hub::start_with(cfg, options).unwrap();
    hub.wait_device(ID, Duration::from_secs(5)).await.unwrap();
    let mut events = hub.subscribe();

    // Derruba o aparelho: a porta fecha e ninguém atende.
    device.abort();
    let next = async |events: &mut tokio::sync::broadcast::Receiver<HubEvent>| {
        tokio::time::timeout(Duration::from_secs(6), events.recv())
            .await
            .expect("evento não chegou")
            .unwrap()
    };
    assert!(matches!(
        next(&mut events).await,
        HubEvent::LinkChanged { .. }
    ));
    let s = hub.device(ID).unwrap();
    assert!(!s.connected && s.reconnecting);
    assert_eq!(s.drops, 1);
    let h = hub.drop_history(ID, 5);
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].back_ms, None);
    assert!(h[0].error.is_some(), "{h:?}");
    assert!(!h[0].after_sleep);

    // Passou da tolerância: agora sim, offline, com o motivo atual.
    while !matches!(next(&mut events).await, HubEvent::Disconnected { .. }) {}
    let s = hub.device(ID).unwrap();
    assert!(!s.connected && !s.reconnecting);
    assert!(s.failure.is_some());

    // O aparelho volta: online de novo, sem contar outra queda.
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let (_press, press_rx) = mpsc::channel(4);
    tokio::spawn(fake_device(listener, press_rx));
    while !matches!(next(&mut events).await, HubEvent::Connected { .. }) {}
    let s = hub.device(ID).unwrap();
    assert!(s.connected && !s.reconnecting && s.failure.is_none());
    assert_eq!(s.drops, 1);
    let h = hub.drop_history(ID, 5);
    assert!(h[0].back_ms.unwrap() >= h[0].at_ms + 3000, "{h:?}");

    hub.clear_drop_history().unwrap();
    assert!(hub.drop_history(ID, 5).is_empty());
    let s = hub.device(ID).unwrap();
    assert!(s.connected && s.drops == 0);
    hub.shutdown().await;
}
