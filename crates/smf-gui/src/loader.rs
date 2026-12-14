use std::{io, path::PathBuf, sync::Arc};

use clap::Parser;
use smf_core::{
    AppConfigState, CoreError, ProfileStore, SmfWorkspace, SteamInstallation, default_backups_dir,
    default_config_dir, discover_steam_accounts, resolve_steam_installation,
};

use crate::state::{LibrarySnapshot, ProfileUpdate, Profiles};

#[derive(Clone, Parser)]
#[command(
    version,
    about = "Edit Steam metadata (v40–v42) in profiles, review changes and restore backups"
)]
pub struct Options {
    /// Steam root, appcache, appinfo directory, appinfo.vdf or a v42 shard.
    #[arg(long, value_name = "PATH")]
    pub appinfo: Option<PathBuf>,
    /// Configuration root. Defaults to steam-meta-forge under XDG config,
    /// macOS Application Support or Windows Roaming AppData.
    #[arg(long, value_name = "PATH")]
    pub config_dir: Option<PathBuf>,
    /// Backup root. Defaults to steam-meta-forge/backups under XDG data,
    /// macOS Application Support or Windows Local AppData.
    #[arg(long, value_name = "PATH")]
    pub backups: Option<PathBuf>,
}

impl Options {
    pub fn profile_store(&self) -> Result<ProfileStore, CoreError> {
        let root = self
            .config_dir
            .clone()
            .map_or_else(default_config_dir, Ok)?;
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
        let backups = self.backups.map_or_else(default_backups_dir, Ok)?;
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
        let ProfileUpdate {
            profiles,
            pending_apply,
        } = load_profiles(&workspace.profiles, None)?.with_pending_apply(&workspace);
        let catalog = workspace.load_catalog(&profiles.patches)?;
        let accounts = discover_steam_accounts(&workspace.installation.root)?;
        Ok(LibrarySnapshot {
            workspace: Arc::new(workspace),
            accounts,
            profiles,
            pending_apply,
            catalog: Arc::new(catalog),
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
        state.steam_account_id = draft.steam_account_id;
        state.interface = draft.interface;
        Ok(())
    })
}

pub fn settings_require_reload(previous: &AppConfigState, next: &AppConfigState) -> bool {
    previous.steam_root_override != next.steam_root_override
        || previous.steam_account_id != next.steam_account_id
        || previous.preferred_languages != next.preferred_languages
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
