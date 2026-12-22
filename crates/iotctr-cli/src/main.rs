//! iotctr: linha de comando para controlar dispositivos Tuya pela rede local.

use std::{path::PathBuf, time::Duration};

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::sync::Arc;

use iotctr_core::{
    DeviceSnapshot, Hub, HubEvent, RoutineFile, Scheduler,
    routines::{self, Trigger},
};
use serde_json::Value;

#[derive(Parser)]
#[command(
    name = "iotctr",
    version,
    about = "Controle local de dispositivos Tuya (IoT Ctr Hub)"
)]
struct Cli {
    /// Arquivo com a lista de dispositivos (gerado pelo tinytuya wizard)
    #[arg(short, long, default_value = "devices.json", global = true)]
    devices: PathBuf,
    /// Arquivo de rotinas (padrão: routines.json ao lado do devices.json)
    #[arg(long, global = true)]
    rotinas: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Procura dispositivos Tuya na rede local
    Scan {
        #[arg(default_value_t = 6)]
        segundos: u64,
    },
    /// Lista os dispositivos do arquivo
    List,
    /// Mostra o status de um dispositivo, ou de todos se omitir o nome
    Status { nome: Option<String> },
    /// Liga um dispositivo
    On { nome: String },
    /// Desliga um dispositivo
    Off { nome: String },
    /// Inverte o estado (liga/desliga)
    Toggle {
        nome: String,
        /// DP a inverter (número ou código); padrão: o liga/desliga principal
        #[arg(long)]
        dp: Option<String>,
    },
    /// Define um DP qualquer, pelo número ou código. Valor: true/false, número ou texto
    Set {
        nome: String,
        dp: String,
        valor: String,
    },
    /// Acompanha em tempo real um dispositivo, ou todos se omitir o nome (Ctrl-C sai)
    Monitor { nome: Option<String> },
    /// Lista as rotinas e quando cada uma roda de novo
    Rotinas,
    /// Executa uma rotina agora, pelo id ou nome
    Executar { rotina: String },
    /// Fica rodando e executa as rotinas na hora certa (Ctrl-C sai)
    Rodar,
    /// Busca aparelhos e chaves na nuvem Tuya e atualiza o devices.json
    /// (contas Smart Life, Tuya Smart etc. vinculadas ao seu projeto Tuya)
    Nuvem {
        /// Access ID / Client ID do projeto no portal Tuya
        #[arg(long)]
        id: String,
        /// Data center: us, us-east, eu, eu-west, in, sg, cn
        #[arg(long, default_value = "us")]
        regiao: String,
    },
}

fn parse_scalar(s: &str) -> Value {
    if let Ok(b) = s.parse::<bool>() {
        return b.into();
    }
    if let Ok(i) = s.parse::<i64>() {
        return i.into();
    }
    Value::String(s.to_string())
}

fn on_off(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "LIGADO",
        Some(false) => "desligado",
        None => "?",
    }
}

fn print_snapshot(hub: &Hub, s: &DeviceSnapshot) {
    let conn = match (s.connected, s.reconnecting) {
        (true, _) => "online",
        (_, true) => "reconectando",
        _ => "OFFLINE",
    };
    println!("{}  [{}]  {}", s.name, conn, on_off(s.is_on()));
    let cfg = hub.config(&s.id).ok();
    for (dp, v) in &s.dps {
        let code = cfg.as_ref().and_then(|c| c.dp_code(dp)).unwrap_or("");
        println!("    DP {dp:>3} {code:<16} = {v}");
    }
}

fn confirm_msg(ok: bool) -> &'static str {
    if ok {
        "confirmado"
    } else {
        "enviado, sem confirmação do aparelho"
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let cli = Cli::parse();

    if let Cmd::Scan { segundos } = cli.cmd {
        println!("procurando por {segundos}s...");
        let found = iotctr_core::scan(Duration::from_secs(segundos)).await?;
        if found.is_empty() {
            println!(
                "nenhum dispositivo encontrado (o PC está na mesma rede? o firewall liberou?)"
            );
        }
        for d in &found {
            println!("id={}  ip={}  versão={:?}", d.id, d.ip, d.version);
        }
        return Ok(());
    }

    let routines_path = cli
        .rotinas
        .clone()
        .unwrap_or_else(|| cli.devices.with_file_name("routines.json"));

    if let Cmd::Rotinas = cli.cmd {
        let file = RoutineFile::load(&routines_path)?;
        if file.routines.is_empty() {
            println!("nenhuma rotina em {}", routines_path.display());
            return Ok(());
        }
        let now = chrono::Local::now();
        for r in &file.routines {
            let next = match &r.trigger {
                Trigger::OnFor { .. } => "quando ligado".to_string(),
                t => routines::next_fire(t, now, file.location)
                    .map(|n| n.format("%d/%m %H:%M").to_string())
                    .unwrap_or_else(|| "—".into()),
            };
            let st = if r.enabled { "ativa" } else { "pausada" };
            println!(
                "[{st:<7}] {:<24} próxima: {next:<14} {}",
                r.name,
                r.describe()
            );
        }
        return Ok(());
    }

    if let Cmd::Nuvem { id, regiao } = &cli.cmd {
        let region = iotctr_core::cloud::Region::parse(regiao).ok_or_else(|| {
            anyhow::anyhow!(
                "região '{regiao}' desconhecida (use us, us-east, eu, eu-west, in, sg, cn)"
            )
        })?;
        let secret = match std::env::var("IOTCTR_TUYA_SECRET") {
            Ok(s) if !s.is_empty() => s,
            _ => rpassword::prompt_password("Access Secret (não aparece ao digitar): ")?,
        };
        println!("entrando na nuvem Tuya ({})...", region.label());
        let cloud = iotctr_core::cloud::TuyaCloud::connect(region, id, &secret).await?;
        let mut fresh = cloud.fetch_configs().await?;
        println!(
            "{} aparelho(s) na nuvem; procurando na rede local...",
            fresh.len()
        );
        let n = iotctr_core::cloud::fill_from_lan(&mut fresh, Duration::from_secs(6))
            .await
            .unwrap_or(0);
        println!("{n} encontrado(s) na rede");
        let existing = if cli.devices.is_file() {
            iotctr_core::DeviceConfig::load(&cli.devices)?
        } else {
            Vec::new()
        };
        let (merged, rep) = iotctr_core::cloud::merge(existing, fresh);
        iotctr_core::cloud::save_devices(&cli.devices, &merged)?;
        println!("salvo em {}", cli.devices.display());
        for (label, list) in [
            ("novos", &rep.added),
            ("chave atualizada", &rep.key_changed),
            ("sem mudança", &rep.unchanged),
            ("mantidos (fora da nuvem)", &rep.kept),
        ] {
            if !list.is_empty() {
                println!("  {label}: {}", list.join(", "));
            }
        }
        return Ok(());
    }

    let hub = Hub::from_file(&cli.devices)?;
    let wait = Duration::from_secs(10);

    match cli.cmd {
        Cmd::Scan { .. } | Cmd::Rotinas | Cmd::Nuvem { .. } => unreachable!(),
        Cmd::Executar { rotina } => {
            let file = RoutineFile::load(&routines_path)?;
            let q = rotina.to_lowercase();
            let r = file
                .routines
                .iter()
                .find(|r| r.id == rotina || r.name.to_lowercase() == q)
                .or_else(|| {
                    file.routines
                        .iter()
                        .find(|r| r.name.to_lowercase().contains(&q))
                })
                .ok_or_else(|| anyhow::anyhow!("rotina '{rotina}' não encontrada"))?;
            hub.wait_ready(wait).await;
            let run = routines::run_actions(&hub, r).await;
            if run.errors.is_empty() {
                println!("rotina '{}' executada", run.routine_name);
            } else {
                println!(
                    "rotina '{}' com erros: {}",
                    run.routine_name,
                    run.errors.join("; ")
                );
            }
        }
        Cmd::Rodar => {
            let file = RoutineFile::load(&routines_path)?;
            let n = file.routines.iter().filter(|r| r.enabled).count();
            let hub = Arc::new(hub);
            let sched = Scheduler::start(hub.clone(), file);
            let mut runs = sched.subscribe();
            println!(
                "{n} rotina(s) ativa(s) de {} (Ctrl-C para sair)",
                routines_path.display()
            );
            for (r, t) in sched.upcoming() {
                println!("  próxima: {} -> {}", t.format("%d/%m %H:%M"), r.name);
            }
            loop {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => break,
                    run = runs.recv() => match run {
                        Ok(run) if run.errors.is_empty() => println!("[{}] rotina '{}' executada", run.at.format("%H:%M"), run.routine_name),
                        Ok(run) => println!("[{}] rotina '{}' com erros: {}", run.at.format("%H:%M"), run.routine_name, run.errors.join("; ")),
                        Err(_) => {}
                    }
                }
            }
            return Ok(());
        }
        Cmd::List => {
            for c in hub.configs() {
                println!(
                    "{:<28} id={}  ip={}  versão={}",
                    c.display_name(),
                    c.id,
                    c.address().unwrap_or("(descoberta)"),
                    c.version.as_deref().unwrap_or("auto"),
                );
            }
        }
        Cmd::Status { nome: Some(nome) } => {
            let s = hub.wait_device(&nome, wait).await?;
            print_snapshot(&hub, &s);
        }
        Cmd::Status { nome: None } => {
            hub.wait_ready(wait).await;
            for s in hub.devices() {
                print_snapshot(&hub, &s);
            }
        }
        Cmd::On { nome } => {
            let ok = hub.turn_on(&nome).await?;
            println!("{}: ligado ({})", hub.device(&nome)?.name, confirm_msg(ok));
        }
        Cmd::Off { nome } => {
            let ok = hub.turn_off(&nome).await?;
            println!(
                "{}: desligado ({})",
                hub.device(&nome)?.name,
                confirm_msg(ok)
            );
        }
        Cmd::Toggle { nome, dp } => {
            let new = hub.toggle(&nome, dp.as_deref()).await?;
            println!("{}: agora {}", hub.device(&nome)?.name, on_off(Some(new)));
        }
        Cmd::Set { nome, dp, valor } => {
            let v = parse_scalar(&valor);
            let ok = hub
                .set(&nome, &dp, v.clone(), Duration::from_secs(3))
                .await?;
            println!(
                "{}: {dp} = {v} ({})",
                hub.device(&nome)?.name,
                confirm_msg(ok)
            );
        }
        Cmd::Monitor { nome } => {
            let filter = match &nome {
                Some(n) => Some(hub.device(n)?.id),
                None => None,
            };
            let mut rx = hub.subscribe();
            println!(
                "acompanhando {} (Ctrl-C para sair)",
                nome.as_deref().unwrap_or("todos")
            );
            loop {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => break,
                    ev = rx.recv() => {
                        let ev = match ev {
                            Ok(ev) => ev,
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(_) => break,
                        };
                        if filter.as_deref().is_some_and(|f| f != ev.id()) {
                            continue;
                        }
                        match ev {
                            HubEvent::Connected { name, .. } => println!("[{name}] conectado"),
                            HubEvent::Disconnected { name, .. } => println!("[{name}] offline, ainda tentando reconectar..."),
                            HubEvent::LinkChanged { id, name } => {
                                let why = hub.device(&id).ok().and_then(|s| s.failure);
                                println!("[{name}] sem conexão: {}", why.as_deref().unwrap_or("motivo desconhecido"));
                            }
                            HubEvent::Changed { id, name, changes } => {
                                let cfg = hub.config(&id).ok();
                                let parts: Vec<String> = changes.iter().map(|(dp, v)| {
                                    match cfg.as_ref().and_then(|c| c.dp_code(dp)) {
                                        Some(code) => format!("{code}={v}"),
                                        None => format!("DP{dp}={v}"),
                                    }
                                }).collect();
                                println!("[{name}] {}", parts.join("  "));
                            }
                        }
                    }
                }
            }
        }
    }
    hub.shutdown().await;
    Ok(())
}
