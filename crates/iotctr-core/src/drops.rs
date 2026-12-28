//! Histórico de quedas de conexão: quando, por quanto tempo e com que erro.
//!
//! Fica num JSON simples, para sobreviver ao fechamento do app. Guarda só id e
//! nome do aparelho; nunca chaves, tokens ou endereços.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

/// Quantas quedas ficam guardadas, somando todos os aparelhos.
const KEEP: usize = 500;
/// De quanto em quanto tempo o Hub confere se o PC esteve suspenso.
pub(crate) const TICK: Duration = Duration::from_secs(5);
/// Um intervalo maior que este entre conferências indica suspensão.
const SLEEP_GAP: Duration = Duration::from_secs(30);
/// Quedas até este tempo depois da volta são atribuídas à suspensão.
const AFTER_SLEEP: Duration = Duration::from_secs(120);

/// Uma queda de conexão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropRecord {
    pub id: String,
    pub name: String,
    /// Quando o app percebeu a queda (ms desde 1970).
    pub at_ms: u64,
    /// Quando a conexão voltou. `None` se ainda não voltou, ou se o app fechou antes.
    pub back_ms: Option<u64>,
    /// Motivo em texto para o usuário.
    pub reason: String,
    /// Erro exato do sistema, quando houve um.
    pub error: Option<String>,
    /// O PC tinha acabado de voltar da suspensão.
    #[serde(default)]
    pub after_sleep: bool,
}

struct Awake {
    last_tick: SystemTime,
    woke_at: Option<SystemTime>,
}

/// O histórico, em memória e (se houver caminho) em disco.
pub(crate) struct DropLog {
    path: Option<PathBuf>,
    records: Mutex<Vec<DropRecord>>,
    awake: Mutex<Awake>,
}

impl DropLog {
    pub(crate) fn open(path: Option<PathBuf>) -> DropLog {
        let records = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| {
                serde_json::from_str(&t)
                    .inspect_err(|e| log::warn!("histórico de quedas ilegível: {e}"))
                    .ok()
            })
            .unwrap_or_default();
        DropLog {
            path,
            records: Mutex::new(records),
            awake: Mutex::new(Awake {
                last_tick: SystemTime::now(),
                woke_at: None,
            }),
        }
    }

    /// Registra uma queda e devolve o horário, que a identifica em [`back`](Self::back).
    pub(crate) fn dropped(&self, id: &str, name: &str, reason: String) -> u64 {
        let now = SystemTime::now();
        let at_ms = millis(now);
        let error = take_socket_error(id);
        let record = DropRecord {
            id: id.into(),
            name: name.into(),
            at_ms,
            back_ms: None,
            reason: error.as_deref().and_then(explain).unwrap_or(reason),
            error,
            after_sleep: self.just_woke(now),
        };
        let mut all = self.records.lock().unwrap();
        all.push(record);
        let extra = all.len().saturating_sub(KEEP);
        all.drain(..extra);
        self.save(&all);
        at_ms
    }

    /// A conexão que caiu em `at_ms` voltou.
    pub(crate) fn back(&self, id: &str, at_ms: u64) {
        let mut all = self.records.lock().unwrap();
        if let Some(r) = all
            .iter_mut()
            .rev()
            .find(|r| r.id == id && r.at_ms == at_ms)
        {
            r.back_ms = Some(millis(SystemTime::now()));
            self.save(&all);
        }
    }

    /// Quedas de um aparelho, da mais nova para a mais antiga.
    pub(crate) fn of(&self, id: &str, max: usize) -> Vec<DropRecord> {
        let all = self.records.lock().unwrap();
        all.iter()
            .rev()
            .filter(|r| r.id == id)
            .take(max)
            .cloned()
            .collect()
    }

    /// Apaga tudo, no disco e na memória. Se o disco falhar, nada é apagado.
    pub(crate) fn clear(&self) -> std::io::Result<()> {
        let mut all = self.records.lock().unwrap();
        self.write(&[])?;
        all.clear();
        Ok(())
    }

    /// Chamado a cada [`TICK`]; um salto no relógio mostra que o PC dormiu.
    pub(crate) fn tick(&self, now: SystemTime) {
        let mut a = self.awake.lock().unwrap();
        if gap(a.last_tick, now) > SLEEP_GAP {
            a.woke_at = Some(now);
        }
        a.last_tick = now;
    }

    fn just_woke(&self, now: SystemTime) -> bool {
        let a = self.awake.lock().unwrap();
        // A queda pode ser percebida antes da primeira conferência após a volta.
        gap(a.last_tick, now) > SLEEP_GAP || a.woke_at.is_some_and(|t| gap(t, now) < AFTER_SLEEP)
    }

    fn save(&self, all: &[DropRecord]) {
        if let Err(e) = self.write(all) {
            log::warn!("não consegui gravar o histórico de quedas: {e}");
        }
    }

    /// Grava num arquivo temporário e troca, para nunca deixar um JSON pela metade.
    fn write(&self, all: &[DropRecord]) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(all)?)?;
        std::fs::rename(&tmp, path)
    }
}

fn gap(from: SystemTime, to: SystemTime) -> Duration {
    to.duration_since(from).unwrap_or_default()
}

fn millis(t: SystemTime) -> u64 {
    gap(UNIX_EPOCH, t).as_millis() as u64
}

/// O que o erro do sistema diz sobre quem encerrou a conexão.
fn explain(error: &str) -> Option<String> {
    // Códigos do Windows e, para os testes, do Linux.
    let os = |codes: &[u32]| {
        codes
            .iter()
            .any(|c| error.contains(&format!("(os error {c})")))
    };
    let why = if error.contains("unexpected end of file") {
        "o aparelho fechou a conexão"
    } else if os(&[10054, 104]) {
        "a conexão foi cancelada do outro lado (reset)"
    } else if os(&[10053, 10060, 110]) {
        "o PC desistiu da conexão por falta de resposta"
    } else {
        return None;
    };
    Some(why.into())
}

// ---- Erro exato do socket ----
//
// A rustuya junta tudo em `LinkFailure::Closed` e só conta o erro do sistema
// numa linha de log de depuração: "{id}: socket error: {erro}". Pegamos dali; se o
// texto mudar numa versão futura, o histórico só perde esse detalhe.

static SOCKET_ERRORS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

struct SocketErrors;

impl log::Log for SocketErrors {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.target().starts_with("rustuya_tokio")
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let Some((id, err)) = r.args().to_string().split_once(": socket error: ") {
            let mut map = SOCKET_ERRORS.lock().unwrap();
            map.get_or_insert_default().insert(id.into(), err.into());
        }
    }

    fn flush(&self) {}
}

/// Passa a guardar o erro exato de cada queda no histórico. Ocupa o logger
/// global do processo; não faz nada se já houver outro.
pub fn capture_socket_errors() {
    if log::set_logger(&SocketErrors).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
}

fn take_socket_error(id: &str) -> Option<String> {
    SOCKET_ERRORS.lock().unwrap().as_mut()?.remove(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_reopening_and_ignores_garbage() {
        let path =
            std::env::temp_dir().join(format!("iotctr-quedas-{}/quedas.json", std::process::id()));
        let log = DropLog::open(Some(path.clone()));
        let at = log.dropped("a", "Ração", "parou de responder".into());
        log.back("a", at);
        log.dropped("b", "Tomada", "x".into());

        let again = DropLog::open(Some(path.clone()));
        let got = again.of("a", 5);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].reason, "parou de responder");
        assert!(got[0].back_ms.unwrap() >= got[0].at_ms);
        assert_eq!(again.of("b", 5)[0].back_ms, None);

        std::fs::write(&path, "{quebrado").unwrap();
        assert!(DropLog::open(Some(path.clone())).of("a", 5).is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn clear_empties_memory_and_disk() {
        let dir = std::env::temp_dir().join(format!("iotctr-limpar-{}", std::process::id()));
        let path = dir.join("quedas.json");
        let log = DropLog::open(Some(path.clone()));
        let at = log.dropped("a", "Ração", "antiga".into());
        log.dropped("b", "Tomada", "antiga".into());
        log.clear().unwrap();
        assert!(log.of("a", 5).is_empty() && log.of("b", 5).is_empty());
        assert!(DropLog::open(Some(path.clone())).of("a", 5).is_empty());

        // A volta de uma queda apagada e a queda seguinte não trazem nada de volta.
        log.back("a", at);
        log.dropped("a", "Ração", "nova".into());
        let got = DropLog::open(Some(path.clone())).of("a", 5);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].reason, "nova");

        // Sem conseguir gravar, avisa e mantém o histórico.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(log.clear().is_err());
        assert_eq!(log.of("a", 5).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_only_the_newest() {
        let log = DropLog::open(None);
        for i in 0..KEEP + 3 {
            log.dropped("a", "Ração", i.to_string());
        }
        let got = log.of("a", KEEP * 2);
        assert_eq!(got.len(), KEEP);
        assert_eq!(got[0].reason, (KEEP + 2).to_string());
    }

    #[test]
    fn notices_the_pc_slept() {
        let log = DropLog::open(None);
        let t = SystemTime::now();
        log.tick(t + TICK);
        assert!(!log.just_woke(t + TICK * 2));
        // Antes da conferência seguinte e logo depois dela.
        let wake = t + Duration::from_secs(3600);
        assert!(log.just_woke(wake));
        log.tick(wake);
        assert!(log.just_woke(wake + TICK));
        for i in 1..=24 {
            log.tick(wake + TICK * i);
        }
        assert!(!log.just_woke(wake + AFTER_SLEEP));
    }

    #[test]
    fn explains_system_errors() {
        let is = |e: &str, s: &str| assert!(explain(e).unwrap().contains(s), "{e}");
        is("unexpected end of file", "aparelho fechou");
        is("Foi forçado o cancelamento (os error 10054)", "reset");
        is("tempo esgotado (os error 10060)", "PC desistiu");
        assert_eq!(explain("outro (os error 1)"), None);
    }
}
