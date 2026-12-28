//! App de desktop (Tauri) para controlar dispositivos Tuya pela rede local.

// Sem janela de console no Windows em modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{path::PathBuf, sync::Arc, time::Duration};

use iotctr_core::{
    DeviceConfig, DeviceSnapshot, Hub, HubOptions,
    cloud::{MergeReport, Scene},
    sharing::{Account, LoginPoll, QrLogin, SharingClient},
};
use serde::Serialize;
use serde_json::Value;
use tauri::{
    AppHandle, Emitter, Manager, State, WindowEvent,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};

struct AppState {
    hub: Option<Arc<Hub>>,
    config_path: PathBuf,
    load_error: std::sync::Mutex<Option<String>>,
    /// Login por QR em andamento.
    qr: tokio::sync::Mutex<Option<QrLogin>>,
    /// Uma sincronização (ou mudança no devices.json) por vez.
    sync_lock: tokio::sync::Mutex<()>,
}

fn when_label(t: chrono::DateTime<chrono::Local>) -> String {
    let today = chrono::Local::now().date_naive();
    let d = t.date_naive();
    let day = if d == today {
        "hoje".to_string()
    } else if d == today.succ_opt().unwrap_or(today) {
        "amanhã".to_string()
    } else {
        t.format("%d/%m").to_string()
    };
    format!("{day} {}", t.format("%H:%M"))
}

#[derive(Serialize, serde::Deserialize, Default)]
struct CloudSettings {
    region: Option<iotctr_core::cloud::Region>,
    client_id: String,
    /// Só é salvo se o usuário marcar "lembrar neste PC" (permite buscar
    /// aparelhos novos sozinho). Fica na pasta de configuração do usuário.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    secret: String,
    /// Aparelhos que vieram desta conta na última busca.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    synced_ids: Vec<String>,
}

/// O que a interface vê das configurações (nunca o segredo em si).
#[derive(Serialize)]
struct CloudSettingsView {
    region: Option<iotctr_core::cloud::Region>,
    client_id: String,
    has_secret: bool,
}

#[derive(Serialize)]
struct RegionOption {
    value: iotctr_core::cloud::Region,
    label: &'static str,
}

#[derive(Serialize)]
struct CloudInfo {
    settings: CloudSettingsView,
    regions: Vec<RegionOption>,
}

fn cloud_settings_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("cloud.json"))
}

fn load_cloud_settings(app: &AppHandle) -> CloudSettings {
    cloud_settings_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_cloud_settings(app: &AppHandle, s: &CloudSettings) {
    if let Some(p) = cloud_settings_path(app) {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
        let _ = std::fs::write(p, serde_json::to_string_pretty(s).unwrap_or_default());
    }
}

#[tauri::command]
fn get_cloud_info(app: AppHandle) -> CloudInfo {
    let s = load_cloud_settings(&app);
    CloudInfo {
        settings: CloudSettingsView {
            region: s.region,
            client_id: s.client_id,
            has_secret: !s.secret.is_empty(),
        },
        regions: iotctr_core::cloud::Region::ALL
            .iter()
            .map(|r| RegionOption {
                value: *r,
                label: r.label(),
            })
            .collect(),
    }
}

/// Conecta na nuvem com a conta de desenvolvedor salva (se o segredo foi lembrado).
async fn saved_dev_cloud(app: &AppHandle) -> Result<Option<iotctr_core::cloud::TuyaCloud>, String> {
    let s = load_cloud_settings(app);
    let (Some(region), false, false) = (s.region, s.client_id.is_empty(), s.secret.is_empty())
    else {
        return Ok(None);
    };
    iotctr_core::cloud::TuyaCloud::connect(region, &s.client_id, &s.secret)
        .await
        .map(Some)
        .map_err(|e| e.to_string())
}

/// Busca a lista na conta de desenvolvedor e grava no devices.json.
async fn dev_sync(
    app: &AppHandle,
    cloud: &iotctr_core::cloud::TuyaCloud,
) -> Result<MergeReport, String> {
    use iotctr_core::cloud;
    let state = app.state::<AppState>();
    let _one_at_a_time = state.sync_lock.lock().await;
    let mut fresh = cloud.fetch_configs().await.map_err(|e| e.to_string())?;
    if fresh.is_empty() {
        return Err("a nuvem não listou nenhum aparelho. Vincule a conta do Smart Life ou Tuya Smart ao projeto (portal Tuya > Devices > Link App Account).".into());
    }
    let path = state.config_path.clone();
    let existing = if path.is_file() {
        DeviceConfig::load(&path).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    // IP e versão ajudam a conectar mais rápido; se a busca falhar, o Hub descobre sozinho.
    if fresh.iter().any(|f| !existing.iter().any(|e| e.id == f.id)) {
        let _ = cloud::fill_from_lan(&mut fresh, Duration::from_secs(5)).await;
    }
    let before = serde_json::to_string(&existing).unwrap_or_default();
    let mut settings = load_cloud_settings(app);
    let (merged, report) = cloud::merge_tracked(existing, fresh, &mut settings.synced_ids);
    save_cloud_settings(app, &settings);
    if serde_json::to_string(&merged).unwrap_or_default() != before {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        cloud::save_devices(&path, &merged).map_err(|e| e.to_string())?;
    }
    Ok(report)
}

/// Busca aparelhos e chaves na nuvem Tuya e atualiza o devices.json.
/// Com `remember`, o Access Secret fica salvo para as próximas buscas automáticas.
/// Sem segredo digitado, usa o salvo.
#[tauri::command]
async fn cloud_import(
    app: AppHandle,
    region: iotctr_core::cloud::Region,
    client_id: String,
    secret: String,
    remember: bool,
) -> Result<MergeReport, String> {
    let mut settings = load_cloud_settings(&app);
    let client_id = client_id.trim().to_string();
    let secret = match secret.trim() {
        "" if settings.client_id == client_id && !settings.secret.is_empty() => {
            settings.secret.clone()
        }
        "" => return Err("digite o Access Secret".into()),
        s => s.to_string(),
    };
    let cloud = iotctr_core::cloud::TuyaCloud::connect(region, &client_id, &secret)
        .await
        .map_err(|e| e.to_string())?;
    if settings.client_id != client_id {
        settings.synced_ids.clear();
    }
    settings.region = Some(region);
    settings.client_id = client_id;
    settings.secret = if remember { secret } else { String::new() };
    save_cloud_settings(&app, &settings);
    let report = dev_sync(&app, &cloud).await?;
    apply_devices(&app).await;
    Ok(report)
}

/// Esquece o Access Secret salvo.
#[tauri::command]
fn cloud_forget_secret(app: AppHandle) {
    let mut s = load_cloud_settings(&app);
    s.secret.clear();
    save_cloud_settings(&app, &s);
}

// ---- Conta Smart Life / Tuya Smart (login por QR) ----

/// De quanto em quanto tempo a lista de aparelhos é conferida com a conta.
const SYNC_EVERY: Duration = Duration::from_secs(5 * 60);

fn account_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|d| d.join("conta-smartlife.json"))
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct AccountView {
    logged_in: bool,
    username: String,
    user_code: String,
    last_sync: Option<String>,
}

fn account_view(acc: Option<&Account>) -> AccountView {
    match acc {
        None => AccountView {
            logged_in: false,
            username: String::new(),
            user_code: String::new(),
            last_sync: None,
        },
        Some(a) => AccountView {
            logged_in: true,
            username: a.session.username.clone(),
            user_code: a.session.user_code.clone(),
            last_sync: a
                .last_sync_ms
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| when_label(t.with_timezone(&chrono::Local))),
        },
    }
}

#[tauri::command]
fn account_status(app: AppHandle) -> Result<AccountView, String> {
    let acc = Account::load(account_path(&app)?).map_err(|e| e.to_string())?;
    Ok(account_view(acc.as_ref()))
}

/// Pede um QR novo; devolve o desenho em SVG.
#[tauri::command]
async fn qr_start(state: State<'_, AppState>, user_code: String) -> Result<String, String> {
    let login = QrLogin::start(&user_code)
        .await
        .map_err(|e| e.to_string())?;
    let svg = login.qr_svg().map_err(|e| e.to_string())?;
    *state.qr.lock().await = Some(login);
    Ok(svg)
}

/// Confere se o QR já foi confirmado no celular. Ao entrar, salva o login.
#[tauri::command]
async fn qr_poll(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<AccountView>, String> {
    let mut guard = state.qr.lock().await;
    let Some(login) = guard.as_ref() else {
        return Err("nenhum QR em andamento".into());
    };
    match login.poll().await.map_err(|e| e.to_string())? {
        LoginPoll::Waiting => Ok(None),
        LoginPoll::Done(session) => {
            *guard = None;
            let acc = Account::new(session);
            acc.save(account_path(&app)?).map_err(|e| e.to_string())?;
            Ok(Some(account_view(Some(&acc))))
        }
    }
}

/// Traz a lista da conta para o devices.json (novos, renomeados, removidos).
async fn sync_account(app: &AppHandle, lan: bool) -> Result<Option<MergeReport>, String> {
    let state = app.state::<AppState>();
    let _one_at_a_time = state.sync_lock.lock().await;
    let path = account_path(app)?;
    let Some(mut acc) = Account::load(&path).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let r = acc
        .sync_devices(&state.config_path, lan.then_some(Duration::from_secs(5)))
        .await;
    // Salva sempre: o token pode ter sido renovado mesmo se a busca falhou.
    acc.save(&path).map_err(|e| e.to_string())?;
    r.map(Some).map_err(|e| e.to_string())
}

#[tauri::command]
async fn account_sync(app: AppHandle) -> Result<MergeReport, String> {
    let rep = sync_account(&app, true)
        .await?
        .ok_or_else(|| "entre com a conta primeiro".to_string())?;
    apply_devices(&app).await;
    Ok(rep)
}

/// Confere todas as contas salvas (QR e desenvolvedor) e aplica a lista nova
/// na hora, sem reiniciar. Devolve o que mudou (vazio se nada).
async fn sync_all(app: &AppHandle) -> Result<MergeReport, String> {
    let mut total = MergeReport::default();
    let mut errors = Vec::new();
    let mut add = |r: MergeReport| {
        total.added.extend(r.added);
        total.key_changed.extend(r.key_changed);
        total.removed.extend(r.removed);
    };
    match sync_account(app, true).await {
        Ok(Some(r)) => add(r),
        Ok(None) => {}
        Err(e) => errors.push(e),
    }
    match saved_dev_cloud(app).await {
        Ok(Some(cloud)) => match dev_sync(app, &cloud).await {
            Ok(r) => add(r),
            Err(e) => errors.push(e),
        },
        Ok(None) => {}
        Err(e) => errors.push(e),
    }
    if total.changed() {
        apply_devices(app).await;
    }
    match (total.changed(), errors.is_empty()) {
        (false, false) => Err(errors.join("; ")),
        _ => Ok(total),
    }
}

/// Botão ⟳: busca aparelhos novos nas contas salvas agora.
#[tauri::command]
async fn sync_now(app: AppHandle) -> Result<MergeReport, String> {
    sync_all(&app).await
}

/// Relê o devices.json e aplica no Hub e na bandeja, sem reiniciar.
async fn apply_devices(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(hub) = state.hub.clone() else {
        return;
    };
    let cfgs = match DeviceConfig::load(&state.config_path) {
        Ok(c) => c,
        Err(e) => {
            *state.load_error.lock().unwrap() = Some(e.to_string());
            let _ = app.emit("devices-reload", ());
            return;
        }
    };
    match hub.reload(cfgs).await {
        Ok(()) => *state.load_error.lock().unwrap() = None,
        Err(e) => *state.load_error.lock().unwrap() = Some(e.to_string()),
    }
    if let Some(tray) = app.tray_by_id("main") {
        if let Ok(menu) = build_menu(app, Some(&hub)) {
            let _ = tray.set_menu(Some(menu));
        }
        update_tray(&tray, &hub);
    }
    let _ = app.emit("devices-reload", ());
}

/// Sai da conta. Os aparelhos continuam no devices.json e funcionando pela rede local.
#[tauri::command]
async fn account_logout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let _one_at_a_time = state.sync_lock.lock().await;
    let path = account_path(&app)?;
    if let Some(acc) = Account::load(&path).map_err(|e| e.to_string())? {
        // Melhor esforço: avisa a nuvem para encerrar este acesso.
        if let Ok(mut c) = iotctr_core::sharing::SharingClient::new(acc.session) {
            let _ = c.logout().await;
        }
    }
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Confere as contas de tempos em tempos; se a lista mudou, aplica e avisa a interface.
fn spawn_account_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            match sync_all(&app).await {
                Ok(rep) if rep.changed() => {
                    let _ = app.emit("account-sync", rep);
                }
                Ok(_) => {}
                Err(e) => log::warn!("sincronização com a conta: {e}"),
            }
            tokio::time::sleep(SYNC_EVERY).await;
        }
    });
}

// ---- Cenas e automações do app do celular ----

/// Apaga o histórico de quedas de todos os aparelhos.
#[tauri::command]
fn clear_drop_history(state: State<'_, AppState>) -> Result<(), String> {
    let hub = state.hub.as_ref().ok_or("o app não conseguiu iniciar")?;
    hub.clear_drop_history()
        .map_err(|e| format!("não consegui limpar o histórico: {e}"))
}

#[derive(Serialize)]
struct ScenesView {
    /// "dev" (conta de desenvolvedor: cenas e automações) ou "qr" (só cenas).
    source: &'static str,
    scenes: Vec<Scene>,
}

#[tauri::command]
async fn scenes_list(app: AppHandle) -> Result<ScenesView, String> {
    let dev_err = match saved_dev_cloud(&app).await {
        Ok(Some(c)) => match c.scenes().await {
            Ok(scenes) => {
                return Ok(ScenesView {
                    source: "dev",
                    scenes,
                });
            }
            Err(e) => Some(needs_service(e, SCENE_SERVICE)),
        },
        Ok(None) => None,
        Err(e) => Some(e),
    };
    match with_sharing(&app, |mut c| async move {
        let r = c.scenes().await;
        (c, r)
    })
    .await
    {
        Some(Ok(scenes)) => Ok(ScenesView {
            source: "qr",
            scenes,
        }),
        Some(Err(e)) => Err(e),
        None => Err(dev_err.unwrap_or_else(|| {
            "entre com a conta (QR) ou salve o Access Secret da conta de desenvolvedor para ver as cenas".into()
        })),
    }
}

/// Roda `f` com o login por QR salvo e guarda o token se ele foi renovado.
/// `None` se não há login.
async fn with_sharing<T, F, Fut>(app: &AppHandle, f: F) -> Option<Result<T, String>>
where
    F: FnOnce(SharingClient) -> Fut,
    Fut: std::future::Future<Output = (SharingClient, iotctr_core::Result<T>)>,
{
    let path = account_path(app).ok()?;
    let mut acc = Account::load(&path).ok()??;
    let client = match SharingClient::new(acc.session.clone()) {
        Ok(c) => c,
        Err(e) => return Some(Err(e.to_string())),
    };
    let (mut client, r) = f(client).await;
    if client.take_changed() {
        acc.session = client.session().clone();
        let _ = acc.save(&path);
    }
    Some(r.map_err(|e| e.to_string()))
}

#[tauri::command]
async fn scene_run(
    app: AppHandle,
    source: String,
    home_id: String,
    id: String,
) -> Result<(), String> {
    if source == "dev" {
        let c = saved_dev_cloud(&app)
            .await?
            .ok_or("Access Secret não está salvo")?;
        return c
            .trigger_scene(&home_id, &id)
            .await
            .map_err(|e| needs_service(e, SCENE_SERVICE));
    }
    with_sharing(&app, |mut c| async move {
        let r = c.trigger_scene(&home_id, &id).await;
        (c, r)
    })
    .await
    .unwrap_or_else(|| Err("entre com a conta primeiro".into()))
}

#[tauri::command]
async fn scene_set_enabled(
    app: AppHandle,
    home_id: String,
    id: String,
    on: bool,
) -> Result<(), String> {
    let c = saved_dev_cloud(&app).await?.ok_or(
        "ativar/pausar automações precisa da conta de desenvolvedor com o Access Secret salvo",
    )?;
    c.set_automation(&home_id, &id, on)
        .await
        .map_err(|e| needs_service(e, SCENE_SERVICE))
}

// ---- Controle universal infravermelho (pela conta de desenvolvedor) ----

/// Erro de API não liberada no projeto da Tuya: diz qual serviço autorizar.
fn needs_service(e: impl ToString, service: &str) -> String {
    let e = e.to_string();
    if e.contains("28841101") || e.contains("28841105") || e.contains("not subscribed") {
        format!(
            "o projeto da Tuya não tem o serviço \"{service}\" autorizado. Em platform.tuya.com, abra Cloud > Development > seu projeto > Service API > Go to Authorize, adicione \"{service}\" e tente de novo."
        )
    } else {
        e
    }
}

const IR_SERVICE: &str = "IR Control Hub Open Service";
const SCENE_SERVICE: &str = "Smart Home Scene Linkage";

async fn dev_cloud_required(app: &AppHandle) -> Result<iotctr_core::cloud::TuyaCloud, String> {
    saved_dev_cloud(app).await?.ok_or_else(|| {
        "os controles do controle universal vêm da conta de desenvolvedor: salve o Access Secret em Conta".to_string()
    })
}

#[tauri::command]
async fn ir_remotes(
    app: AppHandle,
    id: String,
) -> Result<Vec<iotctr_core::cloud::IrRemote>, String> {
    dev_cloud_required(&app)
        .await?
        .ir_remotes(&id)
        .await
        .map_err(|e| needs_service(e, IR_SERVICE))
}

#[tauri::command]
async fn ir_send(
    app: AppHandle,
    id: String,
    remote_id: String,
    category_id: String,
    key: iotctr_core::cloud::IrKey,
) -> Result<(), String> {
    dev_cloud_required(&app)
        .await?
        .ir_send(&id, &remote_id, &category_id, &key)
        .await
        .map_err(|e| needs_service(e, IR_SERVICE))
}

#[tauri::command]
async fn ir_ac(
    app: AppHandle,
    id: String,
    remote_id: String,
    code: String,
    value: i64,
) -> Result<(), String> {
    dev_cloud_required(&app)
        .await?
        .ir_ac(&id, &remote_id, &code, value)
        .await
        .map_err(|e| needs_service(e, IR_SERVICE))
}

// ---- Alimentador: histórico e programação vêm da nuvem ----

#[derive(Serialize)]
struct FeederInfo {
    /// Última refeição servida (ms desde 1970) e porções.
    last_ms: Option<i64>,
    last_portions: Option<i64>,
    /// Programação como o aparelho guarda (base64 ou hex).
    meal_plan: Option<String>,
    /// O que deu errado ao buscar cada parte (para mostrar nos Detalhes).
    errors: Vec<String>,
}

#[tauri::command]
async fn feeder_info(app: AppHandle, id: String) -> Result<FeederInfo, String> {
    let c = dev_cloud_required(&app).await?;
    let mut info = FeederInfo {
        last_ms: None,
        last_portions: None,
        meal_plan: None,
        errors: Vec::new(),
    };
    let now = chrono::Utc::now().timestamp_millis();
    let portions = |v: &str| v.trim_matches('"').parse::<i64>().ok().filter(|n| *n > 0);
    match c
        .report_logs(&id, &["feed_report"], now - 7 * 24 * 3600 * 1000, now)
        .await
    {
        Ok(logs) => match logs.iter().find(|l| portions(&l.value).is_some()) {
            Some(l) => {
                info.last_ms = Some(l.event_time);
                info.last_portions = portions(&l.value);
            }
            None => info.errors.push(format!(
                "histórico: nenhuma refeição nos últimos 7 dias ({} registros)",
                logs.len()
            )),
        },
        Err(e) => info.errors.push(format!("histórico: {e}")),
    }
    match c.device_status(&id).await {
        Ok(st) => match st.into_iter().find(|(code, _)| code == "meal_plan") {
            Some((_, Value::String(p))) => info.meal_plan = Some(p),
            _ => info
                .errors
                .push("programação: a nuvem não mandou meal_plan".into()),
        },
        Err(e) => info.errors.push(format!("programação: {e}")),
    }
    Ok(info)
}

// ---- Atualizações (GitHub Releases, assinadas) ----

#[derive(Serialize, serde::Deserialize)]
struct AppSettings {
    /// Procurar versão nova ao abrir o app.
    #[serde(default = "yes")]
    auto_update: bool,
}

fn yes() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings { auto_update: true }
    }
}

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("settings.json"))
}

fn load_settings(app: &AppHandle) -> AppSettings {
    settings_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

#[derive(Serialize)]
struct AboutInfo {
    version: String,
    auto_update: bool,
    autostart: bool,
}

#[tauri::command]
fn get_about(app: AppHandle) -> AboutInfo {
    use tauri_plugin_autostart::ManagerExt;
    AboutInfo {
        version: app.package_info().version.to_string(),
        auto_update: load_settings(&app).auto_update,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
    }
}

/// Liga/desliga "iniciar com o Windows" (abre minimizado na bandeja).
#[tauri::command]
fn set_autostart(app: AppHandle, on: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let al = app.autolaunch();
    if on { al.enable() } else { al.disable() }.map_err(|e| e.to_string())
}

#[tauri::command]
fn set_auto_update(app: AppHandle, on: bool) -> Result<(), String> {
    let p = settings_path(&app).ok_or("pasta de configuração indisponível")?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let s = AppSettings { auto_update: on };
    std::fs::write(p, serde_json::to_string_pretty(&s).unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[derive(Serialize, Clone)]
struct UpdateInfo {
    version: String,
    notes: Option<String>,
}

fn update_err(e: tauri_plugin_updater::Error) -> String {
    let e = e.to_string();
    if e.contains("valid release JSON") {
        // O release mais novo do GitHub não tem o latest.json (versão antiga
        // ou build sem a chave de assinatura).
        "nenhuma versão com atualização automática publicada ainda no GitHub".into()
    } else {
        format!("não consegui procurar atualizações: {e}")
    }
}

/// Procura uma versão nova na página de Releases do GitHub.
#[tauri::command]
async fn update_check(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(update_err)?;
    Ok(update.map(|u| UpdateInfo {
        version: u.version,
        notes: u.body,
    }))
}

/// Baixa a versão nova, confere a assinatura e roda o instalador (o app fecha e volta sozinho).
#[tauri::command]
async fn update_install(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(update_err)?
        .ok_or("você já está na versão mais nova")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("a atualização falhou: {e}"))?;
    app.restart();
}

/// Ao abrir: procura versão nova (se a opção estiver ligada) e avisa a interface.
fn spawn_update_check(app: AppHandle) {
    if !load_settings(&app).auto_update || cfg!(debug_assertions) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        match update_check(app.clone()).await {
            Ok(Some(info)) => {
                let _ = app.emit("update-available", info);
            }
            Ok(None) => {}
            Err(e) => log::warn!("{e}"),
        }
    });
}

#[tauri::command]
fn restart_app(app: AppHandle) {
    app.restart();
}

#[derive(Serialize, Clone)]
struct DpView {
    dp: String,
    code: Option<String>,
    /// Tipo vindo da nuvem: Boolean, Integer, Enum, String, Raw...
    kind: Option<String>,
    /// Faixa/opções (min, max, step, range...).
    values: Value,
    value: Value,
}

#[derive(Serialize, Clone)]
struct DeviceView {
    id: String,
    name: String,
    connected: bool,
    /// Caiu há pouco: a interface mostra "reconectando" em vez de offline.
    reconnecting: bool,
    /// Por que não há conexão agora.
    failure: Option<String>,
    /// Quedas desde que o app abriu ou o histórico foi limpo.
    drops: u32,
    /// As últimas quedas, inclusive de antes de o app abrir.
    history: Vec<iotctr_core::DropRecord>,
    on: Option<bool>,
    /// Tem liga/desliga principal? Se não, a interface não mostra o botão.
    switchable: bool,
    category: Option<String>,
    product: Option<String>,
    dps: Vec<DpView>,
}

#[derive(Serialize)]
struct Overview {
    config_path: String,
    error: Option<String>,
    devices: Vec<DeviceView>,
}

fn view(hub: &Hub, s: &DeviceSnapshot) -> DeviceView {
    let cfg = hub.config(&s.id).ok();
    let info = |dp: &str| cfg.as_ref().and_then(|c| c.mapping.get(dp));
    // Sem mapeamento, só confia no liga/desliga se o DP dele for booleano.
    let switchable = cfg.as_ref().is_some_and(|c| c.has_switch())
        && s.dps.get(&s.switch_dp).is_none_or(Value::is_boolean);
    DeviceView {
        id: s.id.clone(),
        name: s.name.clone(),
        connected: s.connected,
        reconnecting: s.reconnecting,
        failure: s.failure.clone(),
        drops: s.drops,
        history: hub.drop_history(&s.id, 5),
        on: if switchable { s.is_on() } else { None },
        switchable,
        category: cfg.as_ref().and_then(|c| c.category.clone()),
        product: cfg.as_ref().and_then(|c| c.product_name.clone()),
        dps: sorted_dps(s, cfg.as_ref())
            .into_iter()
            .map(|(dp, v)| DpView {
                code: info(&dp).map(|i| i.code.clone()),
                kind: info(&dp).map(|i| i.kind.clone()),
                values: info(&dp).map(|i| i.values.clone()).unwrap_or(Value::Null),
                value: v,
                dp,
            })
            .collect(),
    }
}

/// DPs em ordem numérica (1, 7, 14...), não alfabética (1, 14, 7...). Inclui os
/// do mapeamento que o aparelho não reporta (comandos como "servir ração"), com valor nulo.
fn sorted_dps(s: &DeviceSnapshot, cfg: Option<&DeviceConfig>) -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> = s.dps.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for dp in cfg.into_iter().flat_map(|c| c.mapping.keys()) {
        if !s.dps.contains_key(dp) {
            v.push((dp.clone(), Value::Null));
        }
    }
    v.sort_by_key(|(dp, _)| (dp.parse::<u32>().unwrap_or(u32::MAX), dp.clone()));
    v
}

fn hub<'a>(state: &'a State<'_, AppState>) -> Result<&'a Arc<Hub>, String> {
    state
        .hub
        .as_ref()
        .ok_or_else(|| "nenhum devices.json carregado".to_string())
}

#[tauri::command]
fn get_overview(state: State<'_, AppState>) -> Overview {
    Overview {
        config_path: state.config_path.display().to_string(),
        error: state.load_error.lock().unwrap().clone(),
        devices: state
            .hub
            .as_ref()
            .map(|h| h.devices().iter().map(|s| view(h, s)).collect())
            .unwrap_or_default(),
    }
}

#[tauri::command]
async fn set_power(state: State<'_, AppState>, id: String, on: bool) -> Result<bool, String> {
    let hub = hub(&state)?.clone();
    let r = if on {
        hub.turn_on(&id).await
    } else {
        hub.turn_off(&id).await
    };
    r.map_err(|e| e.to_string())
}

/// Define um DP qualquer (por número ou código). Ex.: servir ração.
#[tauri::command]
async fn set_dp(
    state: State<'_, AppState>,
    id: String,
    dp: String,
    value: Value,
) -> Result<bool, String> {
    let hub = hub(&state)?.clone();
    hub.set(&id, &dp, value, Duration::from_secs(3))
        .await
        .map_err(|e| e.to_string())
}

/// Grava a nova ordem da lista (no próprio devices.json) e aplica.
#[tauri::command]
async fn set_order(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let _one_at_a_time = state.sync_lock.lock().await;
        let mut cfgs = DeviceConfig::load(&state.config_path).map_err(|e| e.to_string())?;
        cfgs.sort_by_key(|c| ids.iter().position(|i| *i == c.id).unwrap_or(usize::MAX));
        iotctr_core::cloud::save_devices(&state.config_path, &cfgs).map_err(|e| e.to_string())?;
    }
    apply_devices(&app).await;
    Ok(())
}

#[tauri::command]
async fn toggle(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let hub = hub(&state)?.clone();
    hub.toggle(&id, None).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn refresh(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let hub = hub(&state)?.clone();
    hub.refresh(&id).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn open_config_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = state
        .config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_default();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let opener = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Procura o devices.json: variável IOTCTR_DEVICES, pasta atual, pasta do
/// executável e por fim a pasta de configuração do app (%APPDATA%\io.github.bacurovisk.iotctrhub).
fn find_config(app: &AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("IOTCTR_DEVICES") {
        candidates.push(p.into());
    }
    candidates.push(PathBuf::from("devices.json"));
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        candidates.push(dir.join("devices.json"));
    }
    let app_dir = app
        .path()
        .app_config_dir()
        .map(|d| d.join("devices.json"))
        .unwrap_or_else(|_| PathBuf::from("devices.json"));
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .unwrap_or(app_dir)
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Atualiza o ícone e a dica da bandeja: azul se algo está ligado.
fn update_tray(tray: &TrayIcon, hub: &Hub) {
    let devs = hub.devices();
    let on: Vec<&str> = devs
        .iter()
        .filter(|d| d.is_on() == Some(true))
        .map(|d| d.name.as_str())
        .collect();
    let offline = devs
        .iter()
        .filter(|d| !d.connected && !d.reconnecting)
        .count();
    let mut tip = if on.is_empty() {
        "IoT Ctr Hub: tudo desligado".to_string()
    } else {
        format!("IoT Ctr Hub: ligado: {}", on.join(", "))
    };
    if offline > 0 {
        tip.push_str(&format!(" ({offline} offline)"));
    }
    let _ = tray.set_tooltip(Some(tip));
    let bytes: &[u8] = if on.is_empty() {
        include_bytes!("../icons/tray-off.png")
    } else {
        include_bytes!("../icons/tray-on.png")
    };
    if let Ok(img) = Image::from_bytes(bytes) {
        let _ = tray.set_icon(Some(img));
    }
}

fn build_menu(app: &AppHandle, hub: Option<&Arc<Hub>>) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(
        app,
        "open",
        "Abrir IoT Ctr Hub",
        true,
        None::<&str>,
    )?)?;
    if let Some(hub) = hub {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for c in hub.configs().into_iter().filter(|c| c.has_switch()) {
            let label = format!("Liga/desliga: {}", c.display_name());
            menu.append(&MenuItem::with_id(
                app,
                format!("toggle:{}", c.id),
                label,
                true,
                None::<&str>,
            )?)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?)?;
    Ok(menu)
}

fn build_tray(app: &AppHandle, hub: Option<&Arc<Hub>>) -> tauri::Result<TrayIcon> {
    let menu = build_menu(app, hub)?;
    TrayIconBuilder::with_id("main")
        .icon(Image::from_bytes(include_bytes!("../icons/tray-off.png"))?)
        .tooltip("IoT Ctr Hub")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| {
            let id = ev.id().as_ref();
            if id == "open" {
                show_main(app);
            } else if id == "quit" {
                app.exit(0);
            } else if let Some(dev) = id.strip_prefix("toggle:") {
                let dev = dev.to_string();
                if let Some(hub) = app.state::<AppState>().hub.clone() {
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = hub.toggle(&dev, None).await {
                            log::warn!("toggle {dev}: {e}");
                        }
                    });
                }
            }
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)
}

/// Argumento usado quando o app abre junto com o Windows: fica só na bandeja.
const START_MINIMIZED: &str = "--minimized";

fn main() {
    tauri::Builder::default()
        // Precisa ser o primeiro plugin. Abrir o app de novo só mostra a janela
        // da cópia que já roda: duas cópias disputariam a conexão dos aparelhos.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == START_MINIMIZED) {
                show_main(app);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(START_MINIMIZED)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            get_overview,
            clear_drop_history,
            set_power,
            toggle,
            refresh,
            open_config_folder,
            set_dp,
            set_order,
            sync_now,
            scenes_list,
            scene_run,
            scene_set_enabled,
            get_cloud_info,
            cloud_import,
            cloud_forget_secret,
            account_status,
            qr_start,
            qr_poll,
            account_sync,
            account_logout,
            get_about,
            set_auto_update,
            set_autostart,
            ir_remotes,
            feeder_info,
            ir_send,
            ir_ac,
            update_check,
            update_install,
            restart_app
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let config_path = find_config(&handle);
            // Hub::start precisa rodar dentro do runtime tokio do Tauri.
            // Sem devices.json (ou com erro), o Hub começa vazio: a primeira
            // sincronização com a conta preenche a lista sem reiniciar.
            let (configs, mut load_error) = if config_path.is_file() {
                match DeviceConfig::load(&config_path) {
                    Ok(c) => (c, None),
                    Err(e) => (Vec::new(), Some(e.to_string())),
                }
            } else {
                (
                    Vec::new(),
                    Some(format!(
                        "devices.json não encontrado. Coloque-o em {}",
                        config_path.display()
                    )),
                )
            };
            iotctr_core::capture_socket_errors();
            let options = HubOptions {
                drop_log: handle
                    .path()
                    .app_config_dir()
                    .ok()
                    .map(|d| d.join("quedas.json")),
                ..HubOptions::default()
            };
            let hub =
                match tauri::async_runtime::block_on(async { Hub::start_with(configs, options) }) {
                    Ok(h) => Some(Arc::new(h)),
                    Err(e) => {
                        load_error = Some(e.to_string());
                        None
                    }
                };

            let tray = build_tray(&handle, hub.as_ref())?;

            if let Some(hub) = hub.clone() {
                let hub2 = hub.clone();
                // Repassa cada mudança do Hub para a interface e para a bandeja.
                let mut rx = hub.subscribe();
                let app_h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        match rx.recv().await {
                            Ok(ev) => {
                                if let Ok(s) = hub.device(ev.id()) {
                                    let _ = app_h.emit("device-update", view(&hub, &s));
                                }
                                update_tray(&tray, &hub);
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                let _ = app_h.emit("devices-reload", ());
                            }
                            Err(_) => break,
                        }
                    }
                });
                // Avisa a interface quando a primeira rodada de conexões terminar.
                let app_h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    hub2.wait_ready(Duration::from_secs(10)).await;
                    let _ = app_h.emit("devices-reload", ());
                });
            }

            app.manage(AppState {
                hub,
                config_path,
                load_error: std::sync::Mutex::new(load_error),
                qr: tokio::sync::Mutex::new(None),
                sync_lock: tokio::sync::Mutex::new(()),
            });
            // A janela começa escondida (tauri.conf.json); só aparece se não
            // foi o Windows que abriu o app.
            if !std::env::args().any(|a| a == START_MINIMIZED) {
                show_main(&handle);
            }
            spawn_account_sync(handle.clone());
            spawn_update_check(handle.clone());
            Ok(())
        })
        .on_window_event(|window, ev| {
            // Fechar a janela só esconde; o app continua na bandeja.
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o app IoT Ctr Hub");
}
