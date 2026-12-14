use std::{env, io, path::PathBuf, sync::Arc};

use clap::Parser;
use smf_core::{
    AppConfigState, CoreError, ProfileStore, SmfWorkspace, SteamInstallation,
    resolve_steam_installation,
};

use crate::state::{LibrarySnapshot, Profiles};

#[derive(Clone, Parser)]
#[command(
    version,
    about = "Edit Steam metadata (v40–v42) in profiles, review changes and restore backups"
)]
pub struct Options {
    /// Steam root, appcache, appinfo directory, appinfo.vdf or a v42 shard.
    #[arg(long, value_name = "PATH")]
    pub appinfo: Option<PathBuf>,
    /// Configuration root (default $XDG_CONFIG_HOME/steam-meta-forge).
    #[arg(long, value_name = "PATH")]
    pub config_dir: Option<PathBuf>,
    /// Backup root (default $XDG_DATA_HOME/steam-meta-forge/backups).
    #[arg(long, value_name = "PATH")]
    pub backups: Option<PathBuf>,
}

fn xdg_root(variable: &str, fallback: &str) -> io::Result<PathBuf> {
    let base = env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .filter(|s| !s.is_empty())
                .map(|home| PathBuf::from(home).join(fallback))
        })
        .ok_or_else(|| {
            io::Error::other(format!("Set {variable} or HOME to locate steam-meta-forge"))
        })?;
    Ok(base.join("steam-meta-forge"))
}

impl Options {
    pub fn profile_store(&self) -> Result<ProfileStore, CoreError> {
        let root = self
            .config_dir
            .clone()
            .map_or_else(|| xdg_root("XDG_CONFIG_HOME", ".config"), Ok)?;
        ProfileStore::open(root)
    }

    // Interface preferences must be available even if Steam discovery fails.
    pub fn load_settings(&self) -> Result<AppConfigState, CoreError> {
        let mut state = self.profile_store()?.ensure_initialized()?;
        state.shortcuts = state.shortcuts.normalized()?;
        Ok(state)
    }

    // Discovery is supplied by the caller so opening a fixture never touches the host library.
    pub fn load(
        self,
        selected: Option<SteamInstallation>,
        installations: &mut Vec<SteamInstallation>,
    ) -> Result<LibrarySnapshot, CoreError> {
        let store = self.profile_store()?;
        let backups = self.backups.map_or_else(
            || xdg_root("XDG_DATA_HOME", ".local/share").map(|p| p.join("backups")),
            Ok,
        )?;
        let configured = store.load_state()?.steam_root_override;
        if let Some(path) = self.appinfo.or(configured) {
            match resolve_steam_installation(Some(&path)) {
                Ok(custom) => {
                    let canonical = custom.appinfo_path.canonicalize()?;
                    installations.retain(|item| {
                        item.appinfo_path.canonicalize().as_ref().ok() != Some(&canonical)
                    });
                    installations.insert(0, custom);
                }
                Err(error) if selected.is_none() => {
                    return Err(io::Error::other(format!("{} — {error}", path.display())).into());
                }
                Err(_) => {}
            }
        }

        let installation = selected
            // The selected installation may have migrated to shards since the last scan.
            .map(|selected| {
                installations
                    .iter()
                    .find(|item| item.root == selected.root)
                    .cloned()
                    .unwrap_or(selected)
            })
            .or_else(|| installations.first().cloned())
            .ok_or(CoreError::SteamNotFound)?;
        let workspace = SmfWorkspace::open(installation, store.config_root(), backups)?;
        let profiles = load_profiles(&workspace.profiles, None)?;
        let catalog = workspace.load_catalog(&profiles.patches)?;
        Ok(LibrarySnapshot {
            workspace: Arc::new(workspace),
            profiles,
            catalog,
        })
    }
}

pub fn save_settings(
    store: &ProfileStore,
    mut draft: AppConfigState,
) -> Result<AppConfigState, CoreError> {
    draft.shortcuts = draft.shortcuts.normalized()?;
    store.update_state(move |state| {
        // The active profile may have changed since the settings dialog opened.
        state.ui_language = draft.ui_language;
        state.preferred_languages = draft.preferred_languages;
        state.steam_root_override = draft.steam_root_override;
        state.interface = draft.interface;
        Ok(())
    })
}

pub fn load_profiles(store: &ProfileStore, target: Option<String>) -> Result<Profiles, CoreError> {
    let mut summaries = store.list_profiles()?;
    let switching = target.is_some();
    let active_profile_id = match target {
        Some(id) => id,
        None => store.active_profile_id()?,
    };
    let patches = Arc::new(store.load_profile(&active_profile_id)?);
    // Do all fallible reads first. A failed switch must leave the active profile alone.
    if switching {
        store.set_active_profile(&active_profile_id)?;
    }
    for summary in &mut summaries {
        summary.active = summary.id == active_profile_id;
    }
    Ok(Profiles {
        summaries,
        active_profile_id,
        patches,
    })
}
