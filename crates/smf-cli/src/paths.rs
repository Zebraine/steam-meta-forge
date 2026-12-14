use std::{
    env, io,
    path::{Path, PathBuf},
};

use clap::Args;
use smf_core::{
    AppPatch, CoreError, PatchSet, V42Store, VdfMap, apply_app_patch, resolve_appinfo_dir,
};
use smf_vdf::VdfError;

use crate::CliError;

#[derive(Args)]
pub struct Paths {
    /// Steam root, appcache or appinfo directory (default: discover Steam).
    #[arg(long, global = true, value_name = "PATH")]
    appinfo: Option<PathBuf>,
    /// Patch file (default: $XDG_CONFIG_HOME/steam-meta-forge/patches.json).
    #[arg(long, global = true, value_name = "PATH")]
    patches: Option<PathBuf>,
    /// Backup root (default: $XDG_DATA_HOME/steam-meta-forge/backups).
    #[arg(long, global = true, value_name = "PATH")]
    backups: Option<PathBuf>,
}

fn xdg_path(var: &str, fallback: &str, name: &str) -> Result<PathBuf, CliError> {
    let base = env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(fallback))
        })
        .ok_or_else(|| CliError::Invalid(format!("set {var} or HOME to locate {name}")))?;
    Ok(base.join("steam-meta-forge").join(name))
}

// Resolve only paths needed by the command. Patch editing can run without Steam.
impl Paths {
    pub fn appinfo_dir(&self) -> Result<PathBuf, CliError> {
        resolve_appinfo_dir(self.appinfo.as_deref()).map_err(|source| match &self.appinfo {
            Some(path) => CliError::AtPath {
                path: path.clone(),
                source,
            },
            None => source.into(),
        })
    }

    pub fn store(&self) -> Result<V42Store, CliError> {
        Ok(V42Store::open(self.appinfo_dir()?)?)
    }

    pub fn app(&self, appid: u32, patch: Option<&AppPatch>) -> Result<VdfMap, CliError> {
        let mut vdf = match self.store()?.load_app(appid) {
            Ok(Some((_, vdf))) => vdf,
            Ok(None) => return Err(CliError::MissingApp(appid)),
            Err(VdfError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                return Err(CliError::MissingApp(appid));
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(patch) = patch {
            apply_app_patch(&mut vdf, patch)?;
        }
        Ok(vdf)
    }

    pub fn patches_path(&self) -> Result<PathBuf, CliError> {
        self.patches.clone().map_or_else(
            || xdg_path("XDG_CONFIG_HOME", ".config", "patches.json"),
            Ok,
        )
    }

    pub fn backups_dir(&self) -> Result<PathBuf, CliError> {
        self.backups
            .clone()
            .map_or_else(|| xdg_path("XDG_DATA_HOME", ".local/share", "backups"), Ok)
    }

    pub fn patches(&self) -> Result<PatchSet, CliError> {
        load_patches(&self.patches_path()?)
    }
}

pub fn load_patches(path: &Path) -> Result<PatchSet, CliError> {
    match PatchSet::load_from_file(path) {
        Ok(patches) => Ok(patches),
        Err(CoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => Ok(PatchSet::default()),
        Err(source) => Err(CliError::AtPath {
            path: path.to_owned(),
            source,
        }),
    }
}
