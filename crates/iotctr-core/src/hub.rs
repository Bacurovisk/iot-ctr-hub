use std::{
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};

use rustuya::tokio::{Device, Discovery, Event, Version};
use serde_json::{Map, Value};
use tokio::{sync::broadcast, task::AbortHandle, time::Instant};

use crate::{DeviceConfig, Error, Result, config::find_index, payload::extract_dps};

/// Algo que aconteceu com um dispositivo.
#[derive(Debug, Clone)]
pub enum HubEvent {
    /// Conexão estabelecida (ou restabelecida).
    Connected { id: String, name: String },
    /// Conexão perdida; o Hub tenta reconectar sozinho.
    Disconnected { id: String, name: String },
    /// Um ou mais DPs mudaram. `changes` traz só o que mudou.
    Changed {
        id: String,
        name: String,
        changes: Map<String, Value>,
    },
}

impl HubEvent {
    pub fn id(&self) -> &str {
        match self {
            HubEvent::Connected { id, .. }
            | HubEvent::Disconnected { id, .. }
            | HubEvent::Changed { id, .. } => id,
        }
    }
}

/// Retrato do estado atual de um dispositivo.
#[derive(Debug, Clone)]
pub struct DeviceSnapshot {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// Últimos valores conhecidos de cada DP.
    pub dps: Map<String, Value>,
    /// Quando o último status chegou.
    pub last_update: Option<SystemTime>,
    /// DP do liga/desliga principal.
    pub switch_dp: String,
}

impl DeviceSnapshot {
    /// Estado do liga/desliga principal, se já conhecido.
    pub fn is_on(&self) -> Option<bool> {
        self.dps.get(&self.switch_dp).and_then(Value::as_bool)
    }
}

#[derive(Default)]
struct State {
    name: String,
    connected: bool,
    dps: Map<String, Value>,
    last_update: Option<SystemTime>,
}

struct Entry {
    cfg: DeviceConfig,
    dev: Device,
    state: Arc<RwLock<State>>,
    task: AbortHandle,
}

/// Gerencia conexões contínuas com vários dispositivos.
///
/// Cada dispositivo ganha uma tarefa em segundo plano que mantém a conexão,
/// reconecta com backoff, guarda o status em cache e publica [`HubEvent`]s.
/// A lista pode mudar com o Hub rodando: veja [`reload`](Self::reload).
pub struct Hub {
    entries: RwLock<Vec<Arc<Entry>>>,
    disco: Discovery,
    events: broadcast::Sender<HubEvent>,
}

impl Hub {
    /// Conecta a todos os dispositivos. Retorna na hora; as conexões sobem em
    /// segundo plano (use [`wait_ready`](Self::wait_ready) para esperar).
    /// Dispositivos sem IP ou versão no arquivo são achados pela descoberta na rede.
    pub fn start(configs: Vec<DeviceConfig>) -> Result<Hub> {
        let disco = Discovery::new()?;
        let (events, _) = broadcast::channel(256);
        let hub = Hub {
            entries: RwLock::new(Vec::with_capacity(configs.len())),
            disco,
            events,
        };
        let entries = configs
            .into_iter()
            .map(|cfg| hub.spawn_entry(cfg).map(Arc::new))
            .collect::<Result<Vec<_>>>()?;
        *hub.entries.write().unwrap() = entries;
        Ok(hub)
    }

    fn spawn_entry(&self, cfg: DeviceConfig) -> Result<Entry> {
        let mut b = Device::builder(cfg.id.clone(), cfg.key.as_bytes().to_vec())
            .rediscover(&self.disco)
            .version(cfg.protocol_version().unwrap_or(Version::Auto));
        if let Some(ip) = cfg.address() {
            b = b.address(ip);
        }
        if let Some(port) = cfg.port {
            b = b.port(port);
        }
        let dev = b.connect()?;
        let state = Arc::new(RwLock::new(State {
            name: cfg.display_name().to_string(),
            ..State::default()
        }));
        let task = tokio::spawn(run_device(
            dev.clone(),
            cfg.id.clone(),
            state.clone(),
            self.events.clone(),
        ))
        .abort_handle();
        Ok(Entry {
            cfg,
            dev,
            state,
            task,
        })
    }

    /// Troca a lista de dispositivos sem parar o Hub: conecta os novos,
    /// desconecta os que saíram, reconecta quem mudou de chave, IP ou versão e
    /// só atualiza nome e mapeamento dos demais. A ordem passa a ser a de `configs`.
    pub async fn reload(&self, configs: Vec<DeviceConfig>) -> Result<()> {
        let mut old: Vec<Arc<Entry>> = self.entries.read().unwrap().clone();
        let mut next = Vec::with_capacity(configs.len());
        let mut stale = Vec::new();
        for cfg in configs {
            let reuse = old
                .iter()
                .position(|e| e.cfg.id == cfg.id)
                .map(|i| old.remove(i));
            match reuse {
                Some(e) if same_connection(&e.cfg, &cfg) => {
                    e.state.write().unwrap().name = cfg.display_name().to_string();
                    next.push(Arc::new(Entry {
                        cfg,
                        dev: e.dev.clone(),
                        state: e.state.clone(),
                        task: e.task.clone(),
                    }));
                }
                Some(e) => {
                    stale.push(e);
                    next.push(Arc::new(self.spawn_entry(cfg)?));
                }
                None => next.push(Arc::new(self.spawn_entry(cfg)?)),
            }
        }
        stale.extend(old);
        *self.entries.write().unwrap() = next;
        for e in stale {
            e.task.abort();
            e.dev.close().await;
        }
        Ok(())
    }

    /// Lê o arquivo e inicia o Hub.
    pub fn from_file(path: impl AsRef<std::path::Path>) -> Result<Hub> {
        Self::start(DeviceConfig::load(path)?)
    }

    /// Recebe os eventos de todos os dispositivos a partir de agora.
    pub fn subscribe(&self) -> broadcast::Receiver<HubEvent> {
        self.events.subscribe()
    }

    fn list(&self) -> Vec<Arc<Entry>> {
        self.entries.read().unwrap().clone()
    }

    /// Espera até que todos estejam conectados e com status, ou até `timeout`.
    /// Retorna quantos ficaram prontos.
    pub async fn wait_ready(&self, timeout: Duration) -> usize {
        let deadline = Instant::now() + timeout;
        loop {
            let list = self.list();
            let ready = list.iter().filter(|e| e.is_ready()).count();
            if ready == list.len() || Instant::now() >= deadline {
                return ready;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Espera um dispositivo específico ficar pronto.
    pub async fn wait_device(&self, query: &str, timeout: Duration) -> Result<DeviceSnapshot> {
        let e = self.entry(query)?;
        let deadline = Instant::now() + timeout;
        while !e.is_ready() {
            if Instant::now() >= deadline {
                return Err(if e.state.read().unwrap().connected {
                    Error::NoStatus(e.cfg.display_name().into())
                } else {
                    // Mostra o motivo real se o driver souber (key/versão errada).
                    match e.dev.watch_error().borrow().clone() {
                        Some(err) => Error::Offline(format!("{} ({err:?})", e.cfg.display_name())),
                        None => Error::Offline(e.cfg.display_name().into()),
                    }
                });
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(e.snapshot())
    }

    /// Configurações carregadas, na ordem atual.
    pub fn configs(&self) -> Vec<DeviceConfig> {
        self.list().iter().map(|e| e.cfg.clone()).collect()
    }

    /// Estado de todos os dispositivos.
    pub fn devices(&self) -> Vec<DeviceSnapshot> {
        self.list().iter().map(|e| e.snapshot()).collect()
    }

    /// Estado de um dispositivo (por nome, parte do nome ou id).
    pub fn device(&self, query: &str) -> Result<DeviceSnapshot> {
        Ok(self.entry(query)?.snapshot())
    }

    /// Configuração de um dispositivo.
    pub fn config(&self, query: &str) -> Result<DeviceConfig> {
        Ok(self.entry(query)?.cfg.clone())
    }

    /// Pede o status atual ao dispositivo (a resposta chega como evento).
    pub async fn refresh(&self, query: &str) -> Result<()> {
        Ok(self.entry(query)?.dev.query().await?)
    }

    /// Define um DP (por número ou código, ex.: "1" ou "switch_1") e espera a
    /// confirmação do dispositivo por até `confirm`. Retorna `true` se confirmou.
    pub async fn set(
        &self,
        query: &str,
        dp: &str,
        value: Value,
        confirm: Duration,
    ) -> Result<bool> {
        let e = self.entry(query)?;
        let dp = e.cfg.resolve_dp(dp);
        e.dev
            .wait_connected(Duration::from_secs(10))
            .await
            .map_err(|_| Error::Offline(e.cfg.display_name().into()))?;

        let mut rx = self.events.subscribe();
        e.dev.set_value(&dp, value.clone()).await?;
        let wait = async {
            loop {
                match rx.recv().await {
                    Ok(HubEvent::Changed { id, changes, .. }) if id == e.cfg.id => {
                        if changes.get(&dp) == Some(&value) {
                            return true;
                        }
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return false,
                }
            }
        };
        // Se o valor já era esse, o aparelho pode não mandar mudança: confere o cache.
        let confirmed = tokio::time::timeout(confirm, wait).await.unwrap_or(false);
        Ok(confirmed || e.state.read().unwrap().dps.get(&dp) == Some(&value))
    }

    /// Liga o liga/desliga principal.
    pub async fn turn_on(&self, query: &str) -> Result<bool> {
        let dp = self.entry(query)?.cfg.switch_dp();
        self.set(query, &dp, Value::Bool(true), Duration::from_secs(3))
            .await
    }

    /// Desliga o liga/desliga principal.
    pub async fn turn_off(&self, query: &str) -> Result<bool> {
        let dp = self.entry(query)?.cfg.switch_dp();
        self.set(query, &dp, Value::Bool(false), Duration::from_secs(3))
            .await
    }

    /// Inverte um DP booleano (o principal se `dp` for `None`). Retorna o novo valor.
    pub async fn toggle(&self, query: &str, dp: Option<&str>) -> Result<bool> {
        let e = self.entry(query)?;
        let dp = dp
            .map(|d| e.cfg.resolve_dp(d))
            .unwrap_or_else(|| e.cfg.switch_dp());
        let snap = self.wait_device(query, Duration::from_secs(10)).await?;
        let cur = snap
            .dps
            .get(&dp)
            .ok_or_else(|| Error::NoStatus(snap.name.clone()))?;
        let cur = cur.as_bool().ok_or_else(|| Error::NotBoolean {
            device: snap.name.clone(),
            dp: dp.clone(),
            value: cur.to_string(),
        })?;
        self.set(query, &dp, Value::Bool(!cur), Duration::from_secs(3))
            .await?;
        Ok(!cur)
    }

    /// Fecha todas as conexões.
    pub async fn shutdown(self) {
        for e in self.list() {
            e.task.abort();
            e.dev.close().await;
        }
        self.disco.close().await;
    }

    fn entry(&self, query: &str) -> Result<Arc<Entry>> {
        let list = self.list();
        let cfgs: Vec<DeviceConfig> = list.iter().map(|e| e.cfg.clone()).collect();
        find_index(&cfgs, query)
            .map(|i| list[i].clone())
            .ok_or_else(|| Error::UnknownDevice(query.to_string()))
    }
}

/// Mudou algo que exige abrir a conexão de novo?
fn same_connection(a: &DeviceConfig, b: &DeviceConfig) -> bool {
    a.key == b.key && a.address() == b.address() && a.version == b.version && a.port == b.port
}

impl Entry {
    fn is_ready(&self) -> bool {
        let s = self.state.read().unwrap();
        s.connected && s.last_update.is_some()
    }

    fn snapshot(&self) -> DeviceSnapshot {
        let s = self.state.read().unwrap();
        DeviceSnapshot {
            id: self.cfg.id.clone(),
            name: self.cfg.display_name().to_string(),
            connected: s.connected,
            dps: s.dps.clone(),
            last_update: s.last_update,
            switch_dp: self.cfg.switch_dp(),
        }
    }
}

/// Aplica os DPs recebidos ao estado e devolve só os que mudaram.
fn merge(state: &mut State, dps: Map<String, Value>) -> Map<String, Value> {
    let first = state.last_update.is_none();
    state.last_update = Some(SystemTime::now());
    let mut changes = Map::new();
    for (k, v) in dps {
        if first || state.dps.get(&k) != Some(&v) {
            changes.insert(k.clone(), v.clone());
        }
        state.dps.insert(k, v);
    }
    changes
}

async fn run_device(
    dev: Device,
    id: String,
    state: Arc<RwLock<State>>,
    events: broadcast::Sender<HubEvent>,
) {
    let mut conn = dev.watch_connected();
    let mut frames = dev.listener();
    let mut was_connected = false;
    let name_of = |s: &Arc<RwLock<State>>| s.read().unwrap().name.clone();

    loop {
        let name = name_of(&state);
        let connected = *conn.borrow_and_update();
        if connected != was_connected {
            was_connected = connected;
            state.write().unwrap().connected = connected;
            let ev = if connected {
                // Ao (re)conectar, pede o status completo.
                let _ = dev.query().await;
                HubEvent::Connected {
                    id: id.clone(),
                    name: name.clone(),
                }
            } else {
                HubEvent::Disconnected {
                    id: id.clone(),
                    name: name.clone(),
                }
            };
            let _ = events.send(ev);
        }

        tokio::select! {
            r = conn.changed() => if r.is_err() { break },
            ev = frames.recv() => match ev {
                Some(Event::Frame(m)) => {
                    if let Some(dps) = extract_dps(&m.payload) {
                        let changes = merge(&mut state.write().unwrap(), dps);
                        if !changes.is_empty() {
                            let _ = events.send(HubEvent::Changed { id: id.clone(), name: name.clone(), changes });
                        }
                    }
                }
                // Perdemos mensagens: pede o status inteiro de novo.
                Some(Event::Lagged(_)) => { let _ = dev.query().await; }
                None => break,
            },
        }
    }
    state.write().unwrap().connected = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn merge_reports_only_changes() {
        let mut s = State::default();
        let c = merge(&mut s, obj(json!({"1": true, "7": 0})));
        assert_eq!(c.len(), 2, "primeiro status conta tudo como mudança");
        let c = merge(&mut s, obj(json!({"1": true, "7": 30})));
        assert_eq!(c, obj(json!({"7": 30})));
        let c = merge(&mut s, obj(json!({"1": true})));
        assert!(c.is_empty());
        assert_eq!(s.dps, obj(json!({"1": true, "7": 30})));
    }
}
