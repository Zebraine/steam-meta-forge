use std::{
    io,
    path::{Path, PathBuf},
};

use clap::Args;
use smf_core::{
    AppConfigState, AppInfoStore, AppPatch, CoreError, PatchSet, ProfileStore, SmfWorkspace,
    SteamInstallation, VdfMap, apply_app_patch, default_backups_dir, default_config_dir,
    resolve_steam_installation,
};

use crate::CliError;

#[derive(Args)]
pub struct Paths {
    /// Steam root, appcache, appinfo directory, appinfo.vdf or a v42 shard.
    #[arg(long, global = true, value_name = "PATH")]
    appinfo: Option<PathBuf>,
    /// Configuration root. Defaults to steam-meta-forge under XDG config,
    /// macOS Application Support or Windows Roaming AppData.
    #[arg(long, global = true, value_name = "PATH")]
    config_dir: Option<PathBuf>,
    /// Use this profile without switching the active profile.
    #[arg(long, global = true, value_name = "ID", conflicts_with = "patches")]
    pub profile: Option<String>,
    /// Read and write a standalone patch file, bypassing profiles.
    #[arg(long, global = true, value_name = "PATH")]
    patches: Option<PathBuf>,
    /// Backup root. Defaults to steam-meta-forge/backups under XDG data,
    /// macOS Application Support or Windows Local AppData.
    #[arg(long, global = true, value_name = "PATH")]
    backups: Option<PathBuf>,
}

pub enum PatchSource<'a> {
    File(&'a Path),
    Profile {
        store: ProfileStore,
        id: String,
        state: AppConfigState,
    },
}

pub struct Context<'a> {
    pub paths: &'a Paths,
    pub source: PatchSource<'a>,
}

impl Paths {
    // clap checks conflicts within one command level, before it propagates global arguments.
    pub fn validate(&self) -> Result<(), CliError> {
        if self.profile.is_some() && self.patches.is_some() {
            return Err(CliError::Invalid(
                "--profile cannot be used with --patches".into(),
            ));
        }
        Ok(())
    }

    pub fn profile_store(&self) -> Result<ProfileStore, CliError> {
        if self.patches.is_some() {
            return Err(CliError::Invalid(
                "profile commands use the configuration directory (--config-dir) and cannot use a standalone --patches file".into(),
            ));
        }
        let root = self
            .config_dir
            .clone()
            .map_or_else(default_config_dir, Ok)?;
        Ok(ProfileStore::open(root)?)
    }

    // Pin the chosen ID for both reads and writes, even if another process switches profiles.
    pub fn resolve(&self) -> Result<Context<'_>, CliError> {
        let source = if let Some(path) = &self.patches {
            PatchSource::File(path)
        } else {
            let store = self.profile_store()?;
            let state = if self.profile.is_some() {
                store.load_state()?
            } else {
                store.ensure_initialized()?
            };
            let id = self
                .profile
                .as_ref()
                .unwrap_or(&state.active_profile)
                .clone();
            PatchSource::Profile { store, id, state }
        };
        Ok(Context {
            paths: self,
            source,
        })
    }

    pub fn backups_dir(&self) -> Result<PathBuf, CliError> {
        Ok(self.backups.clone().map_or_else(default_backups_dir, Ok)?)
    }
}

impl Context<'_> {
    pub fn preferred_account_id(&self) -> Option<&str> {
        match &self.source {
            PatchSource::Profile { state, .. } => state.steam_account_id.as_deref(),
            PatchSource::File(_) => None,
        }
    }

    pub fn artwork_workspace(&self) -> Result<SmfWorkspace, CliError> {
        let PatchSource::Profile { store, .. } = &self.source else {
            return Err(CliError::Invalid(
                "managed artwork cannot use standalone --patches".into(),
            ));
        };
        Ok(SmfWorkspace::open(
            self.installation()?,
            store.config_root(),
            self.paths.backups_dir()?,
        )?)
    }

    pub fn patches(&self) -> Result<PatchSet, CliError> {
        match &self.source {
            PatchSource::Profile { store, id, .. } => Ok(store.load_profile(id)?),
            PatchSource::File(path) => match PatchSet::load_from_file(path) {
                Ok(patches) => Ok(patches),
                Err(CoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                    Ok(PatchSet::default())
                }
                Err(source) => Err(CliError::AtPath {
                    path: path.to_path_buf(),
                    source,
                }),
            },
        }
    }

    pub fn save_patches(&self, patches: &PatchSet) -> Result<(), CliError> {
        match &self.source {
            PatchSource::Profile { store, id, .. } => Ok(store.save_profile(id, patches)?),
            PatchSource::File(path) => {
                patches
                    .save_to_file(path)
                    .map_err(|source| CliError::AtPath {
                        path: path.to_path_buf(),
                        source,
                    })
            }
        }
    }

    pub fn languages(&self) -> Vec<&str> {
        match &self.source {
            PatchSource::File(_) => vec!["english"],
            PatchSource::Profile { state, .. } => state
                .preferred_languages
                .iter()
                .map(String::as_str)
                .collect(),
        }
    }

    // Keep Steam discovery lazy so profile and patch editing work offline.
    pub fn installation(&self) -> Result<SteamInstallation, CliError> {
        let path = self.paths.appinfo.as_deref().or(match &self.source {
            PatchSource::Profile { state, .. } => state.steam_root_override.as_deref(),
            PatchSource::File(_) => None,
        });
        resolve_steam_installation(path).map_err(|source| match path {
            Some(path) => CliError::AtPath {
                path: path.to_owned(),
                source,
            },
            None => source.into(),
        })
    }

    pub fn store(&self) -> Result<AppInfoStore, CliError> {
        Ok(AppInfoStore::open(&self.installation()?.appinfo_path)?)
    }
}

pub fn load_app(
    store: &AppInfoStore,
    appid: u32,
    patch: Option<&AppPatch>,
) -> Result<VdfMap, CliError> {
    let (_, mut vdf) = store.load_app(appid)?.ok_or(CliError::MissingApp(appid))?;
    if let Some(patch) = patch {
        apply_app_patch(&mut vdf, patch)?;
    }
    Ok(vdf)
}
