mod store;

use std::{
    fs, io,
    path::{Path, PathBuf},
    str::FromStr,
};

use serde::{Deserialize, Serialize};

use crate::{AppArtwork, AppPatch, CoreError, PatchSet, SteamAccount};
pub use store::ManagedArtworkStore;
pub(crate) use store::{MAX_IMAGE_BYTES, verify_image};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkSlot {
    Capsule,
    Hero,
    Logo,
    Header,
}

impl ArtworkSlot {
    pub const ALL: [Self; 4] = [Self::Capsule, Self::Hero, Self::Logo, Self::Header];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Capsule => "capsule",
            Self::Hero => "hero",
            Self::Logo => "logo",
            Self::Header => "header",
        }
    }

    pub fn grid_filename(self, appid: u32, format: ArtworkFormat) -> String {
        let suffix = match self {
            Self::Capsule => "p",
            Self::Hero => "_hero",
            Self::Logo => "_logo",
            Self::Header => "",
        };
        format!("{appid}{suffix}.{}", format.ext())
    }

    pub fn grid_filenames(self, appid: u32) -> [String; 2] {
        [ArtworkFormat::Jpg, ArtworkFormat::Png].map(|f| self.grid_filename(appid, f))
    }
}

impl FromStr for ArtworkSlot {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|s| s.as_str() == value)
            .ok_or_else(|| {
                CoreError::InvalidSetting("expected capsule, hero, logo or header".into())
            })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkFormat {
    Png,
    Jpg,
}

impl ArtworkFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ArtworkPatch {
    Set {
        sha256: String,
        format: ArtworkFormat,
        width: u32,
        height: u32,
    },
    Clear,
}

impl ArtworkPatch {
    pub(crate) fn validate(&self) -> Result<(), CoreError> {
        if let Self::Set {
            sha256,
            width,
            height,
            ..
        } = self
        {
            store::validate_hash(sha256)?;
            if *width == 0 || *height == 0 {
                return Err(CoreError::InvalidPatch(
                    "artwork dimensions must be positive".into(),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ArtworkPlannedChange {
    pub appid: u32,
    pub slot: ArtworkSlot,
    #[serde(flatten)]
    pub patch: ArtworkPatch,
    pub target_path: Option<PathBuf>,
    pub existing_files: Vec<PathBuf>,
    pub remove_files: Vec<PathBuf>,
}

// Never follow a redirected userdata, account, config or grid directory on write.
pub(crate) fn check_grid_dir(grid: &Path) -> Result<(), CoreError> {
    for dir in grid.ancestors().take(4) {
        if dir.is_symlink() {
            return Err(CoreError::InvalidArtwork(format!(
                "refusing symlink {}",
                dir.display()
            )));
        }
    }
    Ok(())
}

pub(crate) fn grid_file_exists(path: &Path) -> Result<bool, CoreError> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err(CoreError::InvalidArtwork(format!(
            "expected regular file at {}",
            path.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn slot_change(
    grid: &Path,
    appid: u32,
    slot: ArtworkSlot,
    patch: &ArtworkPatch,
    managed_path: Option<&Path>,
) -> Result<Option<ArtworkPlannedChange>, CoreError> {
    let mut existing_files = Vec::new();
    for filename in slot.grid_filenames(appid) {
        let path = grid.join(filename);
        if grid_file_exists(&path)? {
            existing_files.push(path);
        }
    }
    let target_path = match patch {
        ArtworkPatch::Set { sha256, format, .. } => {
            let target = grid.join(slot.grid_filename(appid, *format));
            if existing_files == std::slice::from_ref(&target) {
                let len = target.metadata()?.len();
                if len <= MAX_IMAGE_BYTES
                    && managed_path
                        .map(fs::metadata)
                        .transpose()?
                        .is_none_or(|m| m.len() == len)
                    && store::digest(&fs::read(&target)?) == *sha256
                {
                    return Ok(None);
                }
            }
            Some(target)
        }
        ArtworkPatch::Clear if existing_files.is_empty() => return Ok(None),
        ArtworkPatch::Clear => None,
    };
    let remove_files = existing_files
        .iter()
        .filter(|p| Some(*p) != target_path.as_ref())
        .cloned()
        .collect();
    Ok(Some(ArtworkPlannedChange {
        appid,
        slot,
        patch: patch.clone(),
        target_path,
        existing_files,
        remove_files,
    }))
}

fn plan_app_artwork(
    grid: &Path,
    app: &AppPatch,
    store: &ManagedArtworkStore,
) -> Result<Vec<ArtworkPlannedChange>, CoreError> {
    let mut changes = Vec::new();
    for (&slot, patch) in &app.artwork {
        let managed_path = match patch {
            ArtworkPatch::Set { sha256, format, .. } => Some(store.verify_asset(sha256, *format)?),
            ArtworkPatch::Clear => None,
        };
        if let Some(change) = slot_change(grid, app.appid, slot, patch, managed_path.as_deref())? {
            changes.push(change);
        }
    }
    Ok(changes)
}

pub fn plan_artwork_apply(
    grid_dir: Option<&Path>,
    patches: &PatchSet,
    store: &ManagedArtworkStore,
) -> Result<Vec<ArtworkPlannedChange>, CoreError> {
    patches.validate()?;
    let mut changes = Vec::new();
    if patches.has_enabled_artwork() {
        let grid = grid_dir.ok_or_else(|| {
            CoreError::SteamAccountNotFound("artwork requires a Steam user account".into())
        })?;
        check_grid_dir(grid)?;
        for app in patches
            .apps
            .values()
            .filter(|p| p.enabled && !p.artwork.is_empty())
        {
            changes.extend(plan_app_artwork(grid, app, store)?);
        }
    }
    Ok(changes)
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomGridArtwork {
    pub capsule: Option<PathBuf>,
    pub hero: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    pub header: Option<PathBuf>,
}

impl CustomGridArtwork {
    pub fn resolve(grid_dir: Option<&Path>, appid: u32) -> Self {
        let find = |slot: ArtworkSlot| {
            let grid = grid_dir?;
            slot.grid_filenames(appid)
                .into_iter()
                .map(|name| grid.join(name))
                .find(|path| path.symlink_metadata().is_ok_and(|m| m.is_file()))
        };
        Self {
            capsule: find(ArtworkSlot::Capsule),
            hero: find(ArtworkSlot::Hero),
            logo: find(ArtworkSlot::Logo),
            header: find(ArtworkSlot::Header),
        }
    }
    pub fn get(&self, slot: ArtworkSlot) -> Option<&Path> {
        match slot {
            ArtworkSlot::Capsule => self.capsule.as_deref(),
            ArtworkSlot::Hero => self.hero.as_deref(),
            ArtworkSlot::Logo => self.logo.as_deref(),
            ArtworkSlot::Header => self.header.as_deref(),
        }
    }
}

impl AppArtwork {
    pub fn get(&self, slot: ArtworkSlot) -> Option<&Path> {
        match slot {
            ArtworkSlot::Capsule => self.capsule.as_deref(),
            ArtworkSlot::Hero => self.hero.as_deref(),
            ArtworkSlot::Logo => self.logo.as_deref(),
            ArtworkSlot::Header => self.header.as_deref(),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct ArtworkPreview {
    pub artwork: AppArtwork,
    pub official_artwork: AppArtwork,
    pub custom_grid: CustomGridArtwork,
    pub active_account: Option<SteamAccount>,
    pub pending_artwork_changes: Vec<ArtworkPlannedChange>,
}

impl ArtworkPreview {
    pub fn resolve(
        appid: u32,
        official_artwork: AppArtwork,
        active_account: Option<SteamAccount>,
        patch: Option<&AppPatch>,
        store: Option<&ManagedArtworkStore>,
    ) -> Result<Self, CoreError> {
        let grid = active_account.as_ref().map(|a| a.grid_dir.as_path());
        let custom_grid = CustomGridArtwork::resolve(grid, appid);
        let patch = patch.filter(|p| p.enabled && !p.artwork.is_empty());
        let mut pending_artwork_changes = Vec::new();
        let mut artwork = official_artwork.clone();
        for (slot, path) in [
            (ArtworkSlot::Capsule, &mut artwork.capsule),
            (ArtworkSlot::Hero, &mut artwork.hero),
            (ArtworkSlot::Logo, &mut artwork.logo),
            (ArtworkSlot::Header, &mut artwork.header),
        ] {
            match patch.and_then(|p| p.artwork.get(&slot)) {
                Some(ArtworkPatch::Set { sha256, format, .. }) => {
                    let store = store.ok_or_else(|| {
                        CoreError::InvalidSetting("managed artwork requires a profile".into())
                    })?;
                    *path = Some(store.existing_asset_path(sha256, *format)?);
                }
                Some(ArtworkPatch::Clear) => {}
                None => {
                    if let Some(custom) = custom_grid.get(slot) {
                        *path = Some(custom.to_owned());
                    }
                }
            }
            if let Some(grid) = grid
                && let Some(override_patch) = patch.and_then(|p| p.artwork.get(&slot))
                && let Some(change) =
                    slot_change(grid, appid, slot, override_patch, path.as_deref())?
            {
                pending_artwork_changes.push(change);
            }
        }
        Ok(Self {
            artwork,
            official_artwork,
            custom_grid,
            active_account,
            pending_artwork_changes,
        })
    }
}
