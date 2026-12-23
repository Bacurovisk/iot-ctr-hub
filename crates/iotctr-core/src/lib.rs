//! `iotctr-core`: controle local de dispositivos Tuya (plataforma Tuya) pela rede Wi-Fi.
//!
//! O ponto de entrada é o [`Hub`]: ele abre uma conexão contínua com cada
//! dispositivo do `devices.json`, reconecta sozinho, mantém o último status em
//! cache e publica [`HubEvent`]s para quem quiser acompanhar em tempo real.
//!
//! ```no_run
//! # async fn ex() -> iotctr_core::Result<()> {
//! use iotctr_core::{DeviceConfig, Hub};
//!
//! let devices = DeviceConfig::load("devices.json")?;
//! let hub = Hub::start(devices)?;
//! hub.wait_ready(std::time::Duration::from_secs(10)).await;
//! hub.turn_on("chave").await?;
//! println!("{:?}", hub.device("chave")?.dps);
//! # Ok(()) }
//! ```

pub mod cloud;
mod config;
mod drops;
mod error;
mod hub;
mod payload;
pub mod routines;
pub mod sharing;

pub use config::{DeviceConfig, DpInfo};
pub use drops::{DropRecord, capture_socket_errors};
pub use error::{Error, Result};
pub use hub::{DeviceSnapshot, Hub, HubEvent, HubOptions};
pub use payload::extract_dps;
pub use routines::{RoutineFile, Scheduler};
pub use rustuya::tokio::{DeviceInfo, Discovery};

/// Procura dispositivos Tuya na rede local durante `window`.
pub async fn scan(window: std::time::Duration) -> Result<Vec<DeviceInfo>> {
    let disco = Discovery::new()?;
    let found = disco.scan(window).await;
    disco.close().await;
    Ok(found)
}
