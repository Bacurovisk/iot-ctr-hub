//! Rotinas: ações automáticas por horário, nascer/pôr do sol ou tempo ligado.
//!
//! As rotinas ficam num `routines.json` ao lado do `devices.json`. O
//! [`Scheduler`] roda em segundo plano junto com o [`Hub`] e executa as ações
//! na hora certa. As funções de cálculo ([`next_fire`], [`Routine::describe`])
//! são puras e testáveis sem aparelho.

use std::{collections::HashMap, path::Path, sync::Arc, time::Duration};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::{Error, Hub, HubEvent, Result};

/// Conteúdo do `routines.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RoutineFile {
    /// Coordenadas para calcular nascer e pôr do sol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    #[serde(default)]
    pub routines: Vec<Routine>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Location {
    pub lat: f64,
    pub lon: f64,
}

/// Uma rotina: quando (`trigger`) e o que fazer (`actions`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Routine {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub trigger: Trigger,
    #[serde(default)]
    pub actions: Vec<Action>,
}

fn yes() -> bool {
    true
}

/// Quando a rotina dispara.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    /// Num horário fixo, ex.: `"23:00"`. `days` vazio = todos os dias.
    Time {
        at: String,
        #[serde(default)]
        days: Vec<Weekday>,
    },
    /// No nascer ou pôr do sol, com deslocamento em minutos (negativo = antes).
    Sun {
        event: SunEvent,
        #[serde(default)]
        offset_min: i32,
        #[serde(default)]
        days: Vec<Weekday>,
    },
    /// Quando `device` fica ligado por `minutes` seguidos.
    /// Sem ações, desliga o próprio aparelho.
    OnFor { device: String, minutes: u32 },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SunEvent {
    Sunrise,
    Sunset,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Weekday {
    #[serde(rename = "seg")]
    Mon,
    #[serde(rename = "ter")]
    Tue,
    #[serde(rename = "qua")]
    Wed,
    #[serde(rename = "qui")]
    Thu,
    #[serde(rename = "sex")]
    Fri,
    #[serde(rename = "sab")]
    Sat,
    #[serde(rename = "dom")]
    Sun,
}

impl Weekday {
    fn from_chrono(d: chrono::Weekday) -> Self {
        use chrono::Weekday as W;
        match d {
            W::Mon => Self::Mon,
            W::Tue => Self::Tue,
            W::Wed => Self::Wed,
            W::Thu => Self::Thu,
            W::Fri => Self::Fri,
            W::Sat => Self::Sat,
            W::Sun => Self::Sun,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Mon => "seg",
            Self::Tue => "ter",
            Self::Wed => "qua",
            Self::Thu => "qui",
            Self::Fri => "sex",
            Self::Sat => "sáb",
            Self::Sun => "dom",
        }
    }
}

/// O que fazer com um aparelho.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Action {
    pub device: String,
    #[serde(flatten)]
    pub kind: ActionKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum ActionKind {
    On,
    Off,
    Toggle,
    Set { dp: String, value: Value },
}

impl RoutineFile {
    /// Lê o arquivo; se não existir, devolve um vazio.
    pub fn load(path: impl AsRef<Path>) -> Result<RoutineFile> {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(txt) => {
                let f: RoutineFile = serde_json::from_str(&txt)?;
                f.validate()?;
                Ok(f)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(RoutineFile::default()),
            Err(source) => Err(Error::Io {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    /// Grava o arquivo (formatado, para dar para editar à mão).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        self.validate()?;
        let path = path.as_ref();
        let txt = serde_json::to_string_pretty(self)?;
        std::fs::write(path, txt).map_err(|source| Error::Io {
            path: path.display().to_string(),
            source,
        })
    }

    /// Confere horários e coordenadas.
    pub fn validate(&self) -> Result<()> {
        for r in &self.routines {
            match &r.trigger {
                Trigger::Time { at, .. } => {
                    parse_hhmm(at).ok_or_else(|| {
                        Error::Routine(format!("'{}': horário inválido '{at}' (use HH:MM)", r.name))
                    })?;
                }
                Trigger::Sun { .. } if self.location.is_none() => {
                    return Err(Error::Routine(format!(
                        "'{}' usa nascer/pôr do sol: informe a localização (latitude e longitude)",
                        r.name
                    )));
                }
                Trigger::OnFor { minutes: 0, .. } => {
                    return Err(Error::Routine(format!(
                        "'{}': minutos precisa ser maior que zero",
                        r.name
                    )));
                }
                _ => {}
            }
            if r.actions.is_empty() && !matches!(r.trigger, Trigger::OnFor { .. }) {
                return Err(Error::Routine(format!("'{}' não tem nenhuma ação", r.name)));
            }
        }
        if let Some(l) = self.location
            && (!(-90.0..=90.0).contains(&l.lat) || !(-180.0..=180.0).contains(&l.lon))
        {
            return Err(Error::Routine(
                "latitude/longitude fora do intervalo".into(),
            ));
        }
        Ok(())
    }
}

fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

fn day_allowed(days: &[Weekday], date: NaiveDate) -> bool {
    days.is_empty() || days.contains(&Weekday::from_chrono(date.weekday()))
}

/// Horário do nascer/pôr do sol num dia, já no fuso local.
pub fn sun_time(loc: Location, date: NaiveDate, event: SunEvent) -> Option<DateTime<Local>> {
    let coord = sunrise::Coordinates::new(loc.lat, loc.lon)?;
    let ev = match event {
        SunEvent::Sunrise => sunrise::SolarEvent::Sunrise,
        SunEvent::Sunset => sunrise::SolarEvent::Sunset,
    };
    sunrise::SolarDay::new(coord, date)
        .event_time(ev)
        .map(|t| t.with_timezone(&Local))
}

/// Próximo disparo de um gatilho de horário/sol depois de `after`.
/// `None` para [`Trigger::OnFor`] (que depende do estado do aparelho).
pub fn next_fire(
    trigger: &Trigger,
    after: DateTime<Local>,
    loc: Option<Location>,
) -> Option<DateTime<Local>> {
    let today = after.date_naive();
    for i in 0..=8 {
        let date = today + chrono::Days::new(i);
        let candidate = match trigger {
            Trigger::Time { at, days } if day_allowed(days, date) => {
                let t = parse_hhmm(at)?;
                Local.from_local_datetime(&date.and_time(t)).earliest()
            }
            Trigger::Sun {
                event,
                offset_min,
                days,
            } if day_allowed(days, date) => sun_time(loc?, date, *event)
                .map(|t| t + chrono::Duration::minutes(i64::from(*offset_min))),
            Trigger::OnFor { .. } => return None,
            _ => None,
        };
        if let Some(c) = candidate.filter(|c| *c > after) {
            return Some(c);
        }
    }
    None
}

impl Routine {
    /// Descrição em português, ex.: "Todo dia às 23:00: desligar Chave".
    pub fn describe(&self) -> String {
        let days = |d: &[Weekday]| {
            if d.is_empty() || d.len() == 7 {
                "Todo dia".to_string()
            } else {
                d.iter().map(|w| w.label()).collect::<Vec<_>>().join(", ")
            }
        };
        let when = match &self.trigger {
            Trigger::Time { at, days: d } => format!("{} às {at}", days(d)),
            Trigger::Sun {
                event,
                offset_min,
                days: d,
            } => {
                let ev = match event {
                    SunEvent::Sunrise => "nascer do sol",
                    SunEvent::Sunset => "pôr do sol",
                };
                let off = match offset_min {
                    0 => String::new(),
                    m if *m > 0 => format!("{m} min depois do "),
                    m => format!("{} min antes do ", -m),
                };
                if off.is_empty() {
                    format!("{}, no {ev}", days(d))
                } else {
                    format!("{}, {off}{ev}", days(d))
                }
            }
            Trigger::OnFor { device, minutes } => {
                format!("Quando {device} ficar ligado {minutes} min")
            }
        };
        let what: Vec<String> = if self.actions.is_empty() {
            match &self.trigger {
                Trigger::OnFor { device, .. } => vec![format!("desligar {device}")],
                _ => vec![],
            }
        } else {
            self.actions
                .iter()
                .map(|a| match &a.kind {
                    ActionKind::On => format!("ligar {}", a.device),
                    ActionKind::Off => format!("desligar {}", a.device),
                    ActionKind::Toggle => format!("inverter {}", a.device),
                    ActionKind::Set { dp, value } => format!("{} {dp} = {value}", a.device),
                })
                .collect()
        };
        format!("{when}: {}", what.join(", "))
    }

    /// Ações efetivas (o padrão de "ligado por X min" é desligar o aparelho).
    fn effective_actions(&self) -> Vec<Action> {
        match (&self.trigger, self.actions.is_empty()) {
            (Trigger::OnFor { device, .. }, true) => vec![Action {
                device: device.clone(),
                kind: ActionKind::Off,
            }],
            _ => self.actions.clone(),
        }
    }
}

/// Resultado de uma rotina executada.
#[derive(Debug, Clone, Serialize)]
pub struct RoutineRun {
    pub routine_id: String,
    pub routine_name: String,
    pub at: DateTime<Local>,
    /// Erros de cada ação que falhou (vazio = tudo certo).
    pub errors: Vec<String>,
}

/// Executa as ações de uma rotina agora.
pub async fn run_actions(hub: &Hub, routine: &Routine) -> RoutineRun {
    let mut errors = Vec::new();
    for a in routine.effective_actions() {
        let r = match &a.kind {
            ActionKind::On => hub.turn_on(&a.device).await.map(|_| ()),
            ActionKind::Off => hub.turn_off(&a.device).await.map(|_| ()),
            ActionKind::Toggle => hub.toggle(&a.device, None).await.map(|_| ()),
            ActionKind::Set { dp, value } => hub
                .set(&a.device, dp, value.clone(), Duration::from_secs(3))
                .await
                .map(|_| ()),
        };
        if let Err(e) = r {
            errors.push(format!("{}: {e}", a.device));
        }
    }
    RoutineRun {
        routine_id: routine.id.clone(),
        routine_name: routine.name.clone(),
        at: Local::now(),
        errors,
    }
}

/// Executa rotinas em segundo plano. Clone barato; troque as rotinas com [`update`](Self::update).
#[derive(Clone)]
pub struct Scheduler {
    file_tx: Arc<watch::Sender<RoutineFile>>,
    runs: broadcast::Sender<RoutineRun>,
}

impl Scheduler {
    /// Começa a vigiar as rotinas. Precisa rodar dentro de um runtime tokio.
    pub fn start(hub: Arc<Hub>, file: RoutineFile) -> Scheduler {
        let (file_tx, file_rx) = watch::channel(file);
        let (runs, _) = broadcast::channel(64);
        tokio::spawn(scheduler_loop(hub, file_rx, runs.clone()));
        Scheduler {
            file_tx: Arc::new(file_tx),
            runs,
        }
    }

    /// Troca as rotinas em uso (ex.: depois de editar na interface).
    pub fn update(&self, file: RoutineFile) {
        let _ = self.file_tx.send(file);
    }

    /// Rotinas em uso.
    pub fn current(&self) -> RoutineFile {
        self.file_tx.borrow().clone()
    }

    /// Avisos de cada rotina executada.
    pub fn subscribe(&self) -> broadcast::Receiver<RoutineRun> {
        self.runs.subscribe()
    }

    /// Próximo disparo de cada rotina de horário/sol ativa, em ordem.
    pub fn upcoming(&self) -> Vec<(Routine, DateTime<Local>)> {
        upcoming(&self.current(), Local::now())
    }
}

/// Próximos disparos de um arquivo de rotinas a partir de `now`.
pub fn upcoming(file: &RoutineFile, now: DateTime<Local>) -> Vec<(Routine, DateTime<Local>)> {
    let mut v: Vec<_> = file
        .routines
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| next_fire(&r.trigger, now, file.location).map(|t| (r.clone(), t)))
        .collect();
    v.sort_by_key(|(_, t)| *t);
    v
}

async fn scheduler_loop(
    hub: Arc<Hub>,
    mut file_rx: watch::Receiver<RoutineFile>,
    runs: broadcast::Sender<RoutineRun>,
) {
    let mut events = hub.subscribe();
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    // Próximo disparo de cada rotina de horário/sol (calculado sem "recuperar" o passado).
    let mut next: HashMap<String, DateTime<Local>> = HashMap::new();
    // Prazo de cada rotina "ligado por X min" que está contando.
    let mut deadlines: HashMap<String, DateTime<Local>> = HashMap::new();
    let mut file = file_rx.borrow_and_update().clone();
    reschedule(&file, &mut next, &mut deadlines, &hub, Local::now());

    loop {
        tokio::select! {
            changed = file_rx.changed() => {
                if changed.is_err() { break; }
                file = file_rx.borrow_and_update().clone();
                reschedule(&file, &mut next, &mut deadlines, &hub, Local::now());
            }
            ev = events.recv() => match ev {
                Ok(HubEvent::Changed { id, changes, .. }) => {
                    on_device_change(&file, &hub, &id, &changes, &mut deadlines, Local::now());
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => break,
            },
            _ = tick.tick() => {
                let now = Local::now();
                for r in file.routines.iter().filter(|r| r.enabled) {
                    let due = match &r.trigger {
                        Trigger::OnFor { .. } => deadlines.get(&r.id).is_some_and(|d| *d <= now),
                        _ => next.get(&r.id).is_some_and(|t| *t <= now),
                    };
                    if !due { continue; }
                    // Se o PC dormiu e acordou muito depois, não executa rotina velha.
                    let late = next.get(&r.id).or(deadlines.get(&r.id)).map(|t| now - *t).unwrap_or_default();
                    match &r.trigger {
                        Trigger::OnFor { .. } => { deadlines.remove(&r.id); }
                        t => { match next_fire(t, now, file.location) {
                            Some(n) => { next.insert(r.id.clone(), n); }
                            None => { next.remove(&r.id); }
                        } }
                    }
                    if late > chrono::Duration::minutes(10) {
                        log::warn!("rotina '{}' atrasada {} min, pulando", r.name, late.num_minutes());
                        continue;
                    }
                    let hub = hub.clone();
                    let runs = runs.clone();
                    let r = r.clone();
                    tokio::spawn(async move {
                        let run = run_actions(&hub, &r).await;
                        log::info!("rotina '{}' executada; erros: {:?}", run.routine_name, run.errors);
                        let _ = runs.send(run);
                    });
                }
            }
        }
    }
}

fn reschedule(
    file: &RoutineFile,
    next: &mut HashMap<String, DateTime<Local>>,
    deadlines: &mut HashMap<String, DateTime<Local>>,
    hub: &Hub,
    now: DateTime<Local>,
) {
    next.clear();
    let old = std::mem::take(deadlines);
    for r in file.routines.iter().filter(|r| r.enabled) {
        match &r.trigger {
            Trigger::OnFor { device, minutes } => {
                // Mantém o prazo se já contava; senão começa agora se o aparelho já está ligado.
                if let Some(d) = old.get(&r.id) {
                    deadlines.insert(r.id.clone(), *d);
                } else if hub.device(device).ok().and_then(|s| s.is_on()) == Some(true) {
                    deadlines.insert(
                        r.id.clone(),
                        now + chrono::Duration::minutes(i64::from(*minutes)),
                    );
                }
            }
            t => {
                if let Some(n) = next_fire(t, now, file.location) {
                    next.insert(r.id.clone(), n);
                }
            }
        }
    }
}

fn on_device_change(
    file: &RoutineFile,
    hub: &Hub,
    id: &str,
    changes: &serde_json::Map<String, Value>,
    deadlines: &mut HashMap<String, DateTime<Local>>,
    now: DateTime<Local>,
) {
    for r in file.routines.iter().filter(|r| r.enabled) {
        let Trigger::OnFor { device, minutes } = &r.trigger else {
            continue;
        };
        let Ok(snap) = hub.device(device) else {
            continue;
        };
        if snap.id != id {
            continue;
        }
        match changes.get(&snap.switch_dp).and_then(Value::as_bool) {
            Some(true) => {
                deadlines
                    .entry(r.id.clone())
                    .or_insert(now + chrono::Duration::minutes(i64::from(*minutes)));
            }
            Some(false) => {
                deadlines.remove(&r.id);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap()
    }

    const SAO_PAULO: Location = Location {
        lat: -23.55,
        lon: -46.63,
    };

    #[test]
    fn parses_and_roundtrips() {
        let txt = r#"{
          "location": {"lat": -23.55, "lon": -46.63},
          "routines": [
            {"id": "a", "name": "Desligar à noite", "trigger": {"type": "time", "at": "23:00"},
             "actions": [{"device": "chave", "do": "off"}]},
            {"id": "b", "name": "Pôr do sol", "enabled": false,
             "trigger": {"type": "sun", "event": "sunset", "offset_min": -15, "days": ["seg", "sex"]},
             "actions": [{"device": "chave", "do": "on"}, {"device": "lampada", "do": "set", "dp": "22", "value": 500}]},
            {"id": "c", "name": "Auto-off", "trigger": {"type": "on_for", "device": "chave", "minutes": 30}}
          ]}"#;
        let f: RoutineFile = serde_json::from_str(txt).unwrap();
        f.validate().unwrap();
        assert!(f.routines[0].enabled);
        assert!(!f.routines[1].enabled);
        assert_eq!(
            f.routines[1].actions[1].kind,
            ActionKind::Set {
                dp: "22".into(),
                value: json!(500)
            }
        );
        let back: RoutineFile = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(f, back);
    }

    #[test]
    fn describes_in_portuguese() {
        let f: RoutineFile = serde_json::from_str(r#"{"routines": [
            {"id": "a", "name": "x", "trigger": {"type": "time", "at": "23:00"}, "actions": [{"device": "Chave", "do": "off"}]},
            {"id": "b", "name": "y", "trigger": {"type": "sun", "event": "sunset", "offset_min": -15, "days": ["seg","sex"]}, "actions": [{"device": "Chave", "do": "on"}]},
            {"id": "c", "name": "z", "trigger": {"type": "on_for", "device": "Chave", "minutes": 30}}
        ]}"#).unwrap();
        assert_eq!(
            f.routines[0].describe(),
            "Todo dia às 23:00: desligar Chave"
        );
        assert_eq!(
            f.routines[1].describe(),
            "seg, sex, 15 min antes do pôr do sol: ligar Chave"
        );
        assert_eq!(
            f.routines[2].describe(),
            "Quando Chave ficar ligado 30 min: desligar Chave"
        );
    }

    #[test]
    fn validation_errors() {
        let bad_time: RoutineFile = serde_json::from_str(r#"{"routines": [
            {"id": "a", "name": "x", "trigger": {"type": "time", "at": "25:00"}, "actions": [{"device": "c", "do": "off"}]}]}"#).unwrap();
        assert!(bad_time.validate().is_err());
        let sun_no_loc: RoutineFile = serde_json::from_str(r#"{"routines": [
            {"id": "a", "name": "x", "trigger": {"type": "sun", "event": "sunrise"}, "actions": [{"device": "c", "do": "off"}]}]}"#).unwrap();
        assert!(sun_no_loc.validate().is_err());
        let no_actions: RoutineFile = serde_json::from_str(
            r#"{"routines": [
            {"id": "a", "name": "x", "trigger": {"type": "time", "at": "10:00"}}]}"#,
        )
        .unwrap();
        assert!(no_actions.validate().is_err());
    }

    #[test]
    fn next_time_today_or_tomorrow() {
        let t = Trigger::Time {
            at: "23:00".into(),
            days: vec![],
        };
        assert_eq!(
            next_fire(&t, at(2026, 12, 7, 13, 0), None),
            Some(at(2026, 12, 7, 23, 0))
        );
        assert_eq!(
            next_fire(&t, at(2026, 12, 7, 23, 0), None),
            Some(at(2026, 12, 8, 23, 0))
        );
    }

    #[test]
    fn next_time_respects_weekdays() {
        // 2026-12-07 é segunda-feira.
        let t = Trigger::Time {
            at: "07:30".into(),
            days: vec![Weekday::Sat, Weekday::Sun],
        };
        assert_eq!(
            next_fire(&t, at(2026, 12, 7, 8, 0), None),
            Some(at(2026, 12, 12, 7, 30))
        );
    }

    #[test]
    fn sunset_in_sao_paulo_is_plausible() {
        let t = Trigger::Sun {
            event: SunEvent::Sunset,
            offset_min: 0,
            days: vec![],
        };
        let n = next_fire(&t, at(2026, 12, 7, 0, 0), Some(SAO_PAULO)).unwrap();
        // Em dezembro o sol se põe por volta das 18:50 em São Paulo (horário -03:00).
        let utc = n.with_timezone(&chrono::Utc);
        let local_m3 = utc - chrono::Duration::hours(3);
        assert!(
            (18..=19).contains(&local_m3.time().hour()),
            "pôr do sol estranho: {local_m3}"
        );
        let before = Trigger::Sun {
            event: SunEvent::Sunset,
            offset_min: -30,
            days: vec![],
        };
        assert_eq!(
            next_fire(&before, at(2026, 12, 7, 0, 0), Some(SAO_PAULO)).unwrap(),
            n - chrono::Duration::minutes(30)
        );
        assert!(next_fire(&t, at(2026, 12, 7, 0, 0), None).is_none());
    }

    #[test]
    fn upcoming_sorted_and_skips_disabled() {
        let f: RoutineFile = serde_json::from_str(r#"{"routines": [
            {"id": "late", "name": "x", "trigger": {"type": "time", "at": "23:00"}, "actions": [{"device": "c", "do": "off"}]},
            {"id": "early", "name": "y", "trigger": {"type": "time", "at": "18:00"}, "actions": [{"device": "c", "do": "on"}]},
            {"id": "off", "name": "z", "enabled": false, "trigger": {"type": "time", "at": "14:00"}, "actions": [{"device": "c", "do": "on"}]}
        ]}"#).unwrap();
        let u = upcoming(&f, at(2026, 12, 7, 13, 0));
        let ids: Vec<_> = u.iter().map(|(r, _)| r.id.as_str()).collect();
        assert_eq!(ids, ["early", "late"]);
    }

    use chrono::Timelike;
}
