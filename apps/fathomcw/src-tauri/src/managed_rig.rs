//! The Radio panel's managed rigctld: the model list, start, status and stop.
//!
//! The page can only ask for these commands. None of them runs a shell or an
//! arbitrary program: the only executable ever started is one whose file name
//! is `rigctld` (`rigctld.exe` on Windows), found by fathom-rig or given by the
//! operator, with arguments built from validated settings.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use fathom_rig::rigctld::{find_rigctld, rigctld_version};
use fathom_rig::{radio_models, RigModel, RigctldConfig, RigctldManager, RigctldStatus};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::ShellRadio;

/// How long Apply waits for rigctld to open its port and the radio to answer.
const START_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Saved {
    enabled: bool,
    config: RigctldConfig,
}

/// One manager for the app, plus where its settings are saved.
#[derive(Clone)]
pub struct ManagedRig {
    manager: RigctldManager,
    file: Arc<PathBuf>,
}

impl ManagedRig {
    pub fn new(file: PathBuf) -> Self {
        Self {
            manager: RigctldManager::new(),
            file: Arc::new(file),
        }
    }

    fn load(&self) -> Saved {
        std::fs::read_to_string(&*self.file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self, saved: &Saved) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(saved).map_err(|err| err.to_string())?;
        std::fs::write(&*self.file, text).map_err(|err| format!("{}: {err}", self.file.display()))
    }

    /// Start the saved rigctld in the background if the operator left it on.
    pub fn resume_saved(&self) {
        let saved = self.load();
        if !saved.enabled {
            return;
        }
        let manager = self.manager.clone();
        let _ = std::thread::Builder::new()
            .name("fathom-rigctld-start".into())
            .spawn(move || {
                manager.start(saved.config, Duration::ZERO);
            });
    }

    /// Stop a rigctld Fathom started. Settings stay saved.
    pub fn stop(&self) {
        self.manager.stop();
    }

    /// The CAT link is changing to `link`. Unless that is the managed
    /// rigctld's own address, stop it and leave it off next time.
    pub fn release_unless(&self, link: &str) {
        let mut saved = self.load();
        if saved.enabled && saved.config.cat_link() == link.trim() {
            return;
        }
        self.manager.stop();
        if saved.enabled {
            saved.enabled = false;
            let _ = self.save(&saved);
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelList {
    models: Vec<RigModel>,
    /// The rigctld program the list came from, or "Hamlib library".
    source: String,
}

/// Every radio the installed Hamlib supports, read now.
#[tauri::command]
pub async fn rig_models(path: Option<String>) -> ModelList {
    let path = path.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let (models, source) = radio_models(&path);
        ModelList { models, source }
    })
    .await
    .unwrap_or(ModelList {
        models: Vec::new(),
        source: String::new(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    path: String,
    version: Option<String>,
}

/// Where rigctld is (the operator's path, or the one Fathom would use).
#[tauri::command]
pub async fn rigctld_find(path: Option<String>) -> Result<Found, String> {
    let path = path.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let program = find_rigctld(&path)?;
        Ok(Found {
            version: rigctld_version(&program).ok(),
            path: program.display().to_string(),
        })
    })
    .await
    .map_err(|err| err.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Panel {
    enabled: bool,
    config: RigctldConfig,
    status: RigctldStatus,
    link: String,
}

#[tauri::command]
pub fn rigctld_status(rig: State<'_, ManagedRig>) -> Panel {
    let saved = rig.load();
    Panel {
        link: saved.config.cat_link(),
        enabled: saved.enabled,
        config: saved.config,
        status: rig.manager.status(),
    }
}

/// Save the settings, start rigctld (or use one already answering on its
/// address), and point CAT at it.
#[tauri::command]
pub async fn rigctld_apply(
    rig: State<'_, ManagedRig>,
    radio: State<'_, ShellRadio>,
    config: RigctldConfig,
) -> Result<Panel, String> {
    // Bad settings are refused here, before anything is saved or started.
    config.args()?;
    let saved = Saved {
        enabled: true,
        config: config.clone(),
    };
    rig.save(&saved)?;
    let manager = rig.manager.clone();
    let start = config.clone();
    let status = tauri::async_runtime::spawn_blocking(move || manager.start(start, START_WAIT))
        .await
        .map_err(|err| err.to_string())?;
    let link = config.cat_link();
    crate::use_cat_link(&radio.watch, Some(&link))?;
    Ok(Panel {
        enabled: true,
        config,
        status,
        link,
    })
}

/// Stop the managed rigctld and turn CAT off.
#[tauri::command]
pub async fn rigctld_stop(
    rig: State<'_, ManagedRig>,
    radio: State<'_, ShellRadio>,
) -> Result<Panel, String> {
    let mut saved = rig.load();
    saved.enabled = false;
    rig.save(&saved)?;
    let manager = rig.manager.clone();
    tauri::async_runtime::spawn_blocking(move || manager.stop())
        .await
        .map_err(|err| err.to_string())?;
    if radio.watch.snapshot().link.as_deref() == Some(saved.config.cat_link().as_str()) {
        crate::use_cat_link(&radio.watch, None)?;
    }
    Ok(Panel {
        link: saved.config.cat_link(),
        enabled: false,
        config: saved.config,
        status: rig.manager.status(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_roundtrip_and_switching_radios_turns_it_off() {
        let dir = std::env::temp_dir().join(format!("fathom-managed-rig-{}", std::process::id()));
        let rig = ManagedRig::new(dir.join("rigctld.json"));
        assert!(!rig.load().enabled);
        let config = RigctldConfig {
            model: 3073,
            device: "COM3".into(),
            baud: 115_200,
            civaddr: "0x94".into(),
            listen: "127.0.0.1:4540".into(),
            ..RigctldConfig::default()
        };
        rig.save(&Saved {
            enabled: true,
            config: config.clone(),
        })
        .unwrap();
        assert_eq!(
            rig.load(),
            Saved {
                enabled: true,
                config: config.clone()
            }
        );
        // Applying its own link keeps it on; another radio turns it off.
        rig.release_unless("rigctld:127.0.0.1:4540");
        assert!(rig.load().enabled);
        rig.release_unless("flrig:127.0.0.1:12345");
        assert!(!rig.load().enabled);
        assert_eq!(rig.load().config, config);
        let _ = std::fs::remove_dir_all(dir);
    }
}
