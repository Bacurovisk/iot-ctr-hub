//! App de desktop (Tauri) para controlar dispositivos Tuya pela rede local.

// Sem janela de console no Windows em modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{path::PathBuf, sync::Arc, time::Duration};

use iotctr_core::{
    DeviceSnapshot, Hub, RoutineFile, Scheduler,
    cloud::MergeReport,
    routines::{self, Trigger},
    sharing::{Account, LoginPoll, QrLogin},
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
    load_error: Option<String>,
    routines_path: PathBuf,
    scheduler: Option<Scheduler>,
    /// Rotinas quando não há Hub (sem devices.json): dá para ver, mas não rodam.
    routines_fallback: std::sync::Mutex<RoutineFile>,
    /// Login por QR em andamento.
    qr: tokio::sync::Mutex<Option<QrLogin>>,
    /// Uma sincronização com a conta por vez.
    sync_lock: tokio::sync::Mutex<()>,
}

#[derive(Serialize)]
struct RoutineView {
    id: String,
    description: String,
    /// Próxima execução em texto local ("hoje 23:00"), ou None.
    next: Option<String>,
}

#[derive(Serialize)]
struct RoutinesOverview {
    path: String,
    file: RoutineFile,
    views: Vec<RoutineView>,
    running: bool,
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

fn routines_overview(state: &AppState) -> RoutinesOverview {
    let file = match &state.scheduler {
        Some(s) => s.current(),
        None => state.routines_fallback.lock().unwrap().clone(),
    };
    let now = chrono::Local::now();
    let views = file
        .routines
        .iter()
        .map(|r| RoutineView {
            id: r.id.clone(),
            description: r.describe(),
            next: match (&r.trigger, r.enabled) {
                (_, false) => None,
                (Trigger::OnFor { .. }, _) => Some("quando ligado".into()),
                (t, _) => routines::next_fire(t, now, file.location).map(when_label),
            },
        })
        .collect();
    RoutinesOverview {
        path: state.routines_path.display().to_string(),
        file,
        views,
        running: state.scheduler.is_some(),
    }
}

#[derive(Serialize, serde::Deserialize, Default)]
struct CloudSettings {
    region: Option<iotctr_core::cloud::Region>,
    client_id: String,
}

#[derive(Serialize)]
struct RegionOption {
    value: iotctr_core::cloud::Region,
    label: &'static str,
}

#[derive(Serialize)]
struct CloudInfo {
    settings: CloudSettings,
    regions: Vec<RegionOption>,
}

fn cloud_settings_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("cloud.json"))
}

#[tauri::command]
fn get_cloud_info(app: AppHandle) -> CloudInfo {
    let settings = cloud_settings_path(&app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    CloudInfo {
        settings,
        regions: iotctr_core::cloud::Region::ALL
            .iter()
            .map(|r| RegionOption {
                value: *r,
                label: r.label(),
            })
            .collect(),
    }
}

/// Busca aparelhos e chaves na nuvem Tuya e atualiza o devices.json.
/// O Access Secret não é salvo em lugar nenhum.
#[tauri::command]
async fn cloud_import(
    app: AppHandle,
    state: State<'_, AppState>,
    region: iotctr_core::cloud::Region,
    client_id: String,
    secret: String,
) -> Result<MergeReport, String> {
    use iotctr_core::cloud;
    let cloud = cloud::TuyaCloud::connect(region, &client_id, &secret)
        .await
        .map_err(|e| e.to_string())?;
    let mut fresh = cloud.fetch_configs().await.map_err(|e| e.to_string())?;
    if fresh.is_empty() {
        return Err("a nuvem não listou nenhum aparelho. Vincule a conta do Smart Life ou Tuya Smart ao projeto (portal Tuya > Devices > Link App Account).".into());
    }
    // IP e versão ajudam a conectar mais rápido; se a busca falhar, o Hub descobre sozinho.
    let _ = cloud::fill_from_lan(&mut fresh, Duration::from_secs(5)).await;

    let path = state.config_path.clone();
    let existing = if path.is_file() {
        iotctr_core::DeviceConfig::load(&path).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    let (merged, report) = cloud::merge(existing, fresh);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    cloud::save_devices(&path, &merged).map_err(|e| e.to_string())?;

    if let Some(p) = cloud_settings_path(&app) {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
        let s = CloudSettings {
            region: Some(region),
            client_id,
        };
        let _ = std::fs::write(p, serde_json::to_string_pretty(&s).unwrap_or_default());
    }
    Ok(report)
}

// ---- Conta Smart Life / Tuya Smart (login por QR) ----

/// De quanto em quanto tempo a lista de aparelhos é conferida com a conta.
const SYNC_EVERY: Duration = Duration::from_secs(10 * 60);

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
    sync_account(&app, true)
        .await?
        .ok_or_else(|| "entre com a conta primeiro".to_string())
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

/// Confere a conta de tempos em tempos e avisa a interface se a lista mudou.
fn spawn_account_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            match sync_account(&app, true).await {
                Ok(Some(rep)) if rep.changed() => {
                    let _ = app.emit("account-sync", rep);
                }
                Ok(_) => {}
                Err(e) => log::warn!("sincronização com a conta: {e}"),
            }
            tokio::time::sleep(SYNC_EVERY).await;
        }
    });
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
}

#[tauri::command]
fn get_about(app: AppHandle) -> AboutInfo {
    AboutInfo {
        version: app.package_info().version.to_string(),
        auto_update: load_settings(&app).auto_update,
    }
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

/// Procura uma versão nova na página de Releases do GitHub.
#[tauri::command]
async fn update_check(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| format!("não consegui procurar atualizações: {e}"))?;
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
        .map_err(|e| format!("não consegui procurar atualizações: {e}"))?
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

#[tauri::command]
fn get_routines(state: State<'_, AppState>) -> RoutinesOverview {
    routines_overview(&state)
}

#[tauri::command]
fn save_routines(
    state: State<'_, AppState>,
    file: RoutineFile,
) -> Result<RoutinesOverview, String> {
    file.save(&state.routines_path).map_err(|e| e.to_string())?;
    match &state.scheduler {
        Some(s) => s.update(file),
        None => *state.routines_fallback.lock().unwrap() = file,
    }
    Ok(routines_overview(&state))
}

#[tauri::command]
async fn run_routine(state: State<'_, AppState>, id: String) -> Result<Vec<String>, String> {
    let hub = hub(&state)?.clone();
    let file = routines_overview(&state).file;
    let r = file
        .routines
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| format!("rotina {id} não encontrada"))?;
    Ok(routines::run_actions(&hub, r).await.errors)
}

#[derive(Serialize, Clone)]
struct DpView {
    dp: String,
    code: Option<String>,
    value: Value,
}

#[derive(Serialize, Clone)]
struct DeviceView {
    id: String,
    name: String,
    connected: bool,
    on: Option<bool>,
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
    DeviceView {
        id: s.id.clone(),
        name: s.name.clone(),
        connected: s.connected,
        on: s.is_on(),
        product: cfg.and_then(|c| c.product_name.clone()),
        dps: sorted_dps(s)
            .into_iter()
            .map(|(dp, v)| DpView {
                dp: dp.clone(),
                code: cfg.and_then(|c| c.dp_code(dp)).map(str::to_string),
                value: v.clone(),
            })
            .collect(),
    }
}

/// DPs em ordem numérica (1, 7, 14...), não alfabética (1, 14, 7...).
fn sorted_dps(s: &DeviceSnapshot) -> Vec<(&String, &Value)> {
    let mut v: Vec<_> = s.dps.iter().collect();
    v.sort_by_key(|(dp, _)| (dp.parse::<u32>().unwrap_or(u32::MAX), (*dp).clone()));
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
        error: state.load_error.clone(),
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
    let offline = devs.iter().filter(|d| !d.connected).count();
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

fn build_tray(app: &AppHandle, hub: Option<&Arc<Hub>>) -> tauri::Result<TrayIcon> {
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
        for c in hub.configs() {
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

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            get_overview,
            set_power,
            toggle,
            refresh,
            open_config_folder,
            get_routines,
            save_routines,
            run_routine,
            get_cloud_info,
            cloud_import,
            account_status,
            qr_start,
            qr_poll,
            account_sync,
            account_logout,
            get_about,
            set_auto_update,
            update_check,
            update_install,
            restart_app
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let config_path = find_config(&handle);
            // Hub::start precisa rodar dentro do runtime tokio do Tauri.
            let (hub, load_error) = if config_path.is_file() {
                match tauri::async_runtime::block_on(async { Hub::from_file(&config_path) }) {
                    Ok(h) => (Some(Arc::new(h)), None),
                    Err(e) => (None, Some(e.to_string())),
                }
            } else {
                (
                    None,
                    Some(format!(
                        "devices.json não encontrado. Coloque-o em {}",
                        config_path.display()
                    )),
                )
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

            // Rotinas ficam ao lado do devices.json.
            let routines_path = config_path.with_file_name("routines.json");
            let (routine_file, routine_error) = match RoutineFile::load(&routines_path) {
                Ok(f) => (f, None),
                Err(e) => (
                    RoutineFile::default(),
                    Some(format!("routines.json com problema: {e}")),
                ),
            };
            let load_error = load_error.or(routine_error);
            let scheduler = hub.clone().map(|h| {
                let s = tauri::async_runtime::block_on(async {
                    Scheduler::start(h, routine_file.clone())
                });
                let mut runs = s.subscribe();
                let app_h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    while let Ok(run) = runs.recv().await {
                        let _ = app_h.emit("routine-run", run);
                    }
                });
                s
            });

            app.manage(AppState {
                hub,
                config_path,
                load_error,
                routines_path,
                scheduler,
                routines_fallback: std::sync::Mutex::new(routine_file),
                qr: tokio::sync::Mutex::new(None),
                sync_lock: tokio::sync::Mutex::new(()),
            });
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
