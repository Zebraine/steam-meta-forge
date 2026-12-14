mod bundle;

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    ArtworkPatch, ArtworkSlot, CoreError, ManagedArtworkStore, PatchSet, ShortcutSettings,
    ThemeSettings, UiLanguage, atomic_write,
};

const CONFIG_SCHEMA_VERSION: u32 = 1;
const DEFAULT_ID: &str = "default";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfigState {
    pub schema_version: u32,
    pub active_profile: String,
    pub steam_root_override: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_account_id: Option<String>,
    pub preferred_languages: Vec<String>,
    pub ui_language: UiLanguage,
    // Keep the string-heavy settings out of line for callers that embed the
    // state by value, while retaining top-level fields in state.json.
    #[serde(flatten)]
    pub interface: Box<InterfaceSettings>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct InterfaceSettings {
    pub theme: ThemeSettings,
    pub shortcuts: ShortcutSettings,
}

impl Deref for AppConfigState {
    type Target = InterfaceSettings;

    fn deref(&self) -> &Self::Target {
        &self.interface
    }
}

impl DerefMut for AppConfigState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.interface
    }
}

impl Default for AppConfigState {
    fn default() -> Self {
        let ui_language = UiLanguage::default();
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            active_profile: DEFAULT_ID.to_owned(),
            steam_root_override: None,
            steam_account_id: None,
            preferred_languages: ui_language.default_steam_languages(),
            ui_language,
            interface: Box::default(),
        }
    }
}

impl AppConfigState {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(CoreError::UnsupportedConfigSchema {
                version: self.schema_version,
            });
        }
        validate_profile_id(&self.active_profile)?;
        if self
            .steam_account_id
            .as_deref()
            .is_some_and(|id| !crate::steam_users::valid_account_id(id))
        {
            return Err(CoreError::InvalidSetting(
                "steam_account_id must be a nonzero numeric account ID".into(),
            ));
        }
        for (index, language) in self.preferred_languages.iter().enumerate() {
            if language.trim().is_empty() || language.contains('\0') {
                return Err(CoreError::InvalidSetting(format!(
                    "preferred_languages[{index}] must be nonempty and contain no NUL"
                )));
            }
        }
        self.theme.validate()?;
        self.shortcuts.validate()
    }
}

pub fn validate_profile_id(id: &str) -> Result<(), CoreError> {
    if id.len() > 64
        || !id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(CoreError::InvalidProfileId(id.to_owned()));
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ProfileSummary {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub app_count: usize,
    pub enabled_app_count: usize,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct ProfileStore {
    root: PathBuf,
}

pub enum ArtworkEdit {
    Set(PathBuf),
    Clear,
    Revert,
}

impl ProfileStore {
    pub fn open(config_root: impl AsRef<Path>) -> Result<Self, CoreError> {
        let store = Self {
            root: config_root.as_ref().to_owned(),
        };
        fs::create_dir_all(store.profiles_dir())?;
        Ok(store)
    }

    pub fn config_root(&self) -> &Path {
        &self.root
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("profiles")
    }

    pub fn artwork_store(&self) -> ManagedArtworkStore {
        ManagedArtworkStore::new(&self.root)
    }

    pub fn set_artwork_from_file(
        &self,
        id: &str,
        appid: u32,
        slot: ArtworkSlot,
        source: &Path,
    ) -> Result<ArtworkPatch, CoreError> {
        let patches = self.edit_artwork(id, appid, slot, ArtworkEdit::Set(source.to_owned()))?;
        Ok(patches.apps[&appid].artwork[&slot].clone())
    }

    pub fn clear_artwork(&self, id: &str, appid: u32, slot: ArtworkSlot) -> Result<(), CoreError> {
        self.edit_artwork(id, appid, slot, ArtworkEdit::Clear)
            .map(drop)
    }

    pub fn revert_artwork(&self, id: &str, appid: u32, slot: ArtworkSlot) -> Result<(), CoreError> {
        self.edit_artwork(id, appid, slot, ArtworkEdit::Revert)
            .map(drop)
    }

    fn edit_artwork(
        &self,
        id: &str,
        appid: u32,
        slot: ArtworkSlot,
        edit: ArtworkEdit,
    ) -> Result<PatchSet, CoreError> {
        let _lock = self.lock()?;
        self.write_artwork(id, self.load_profile(id)?, appid, slot, edit)
    }

    /// Return the saved profile, or None if the caller's active snapshot is stale.
    pub fn edit_active_artwork(
        &self,
        id: &str,
        expected: &PatchSet,
        appid: u32,
        slot: ArtworkSlot,
        edit: ArtworkEdit,
    ) -> Result<Option<PatchSet>, CoreError> {
        let _lock = self.lock()?;
        if self.active_profile_id()? != id {
            return Ok(None);
        }
        let patches = self.load_profile(id)?;
        if patches != *expected {
            return Ok(None);
        }
        self.write_artwork(id, patches, appid, slot, edit).map(Some)
    }

    // Keep ingestion and publication under one lock so another save cannot
    // collect a new image before its profile references it.
    fn write_artwork(
        &self,
        id: &str,
        mut patches: PatchSet,
        appid: u32,
        slot: ArtworkSlot,
        edit: ArtworkEdit,
    ) -> Result<PatchSet, CoreError> {
        match edit {
            ArtworkEdit::Set(source) => {
                let patch = self.artwork_store().ingest_file_for_slot(slot, &source)?;
                patches.set_artwork(appid, slot, patch);
            }
            ArtworkEdit::Clear => {
                ArtworkPatch::Clear.validate(slot)?;
                patches.set_artwork(appid, slot, ArtworkPatch::Clear);
            }
            ArtworkEdit::Revert => patches.revert_artwork(appid, slot),
        }
        let result = self.write_profile(id, &patches, true);
        // A failed write leaves the previous on-disk references authoritative.
        self.gc_artwork(result.is_ok().then_some((id, &patches)))?;
        result?;
        Ok(patches)
    }

    // Call only under .profiles.lock. Do not collect anything unless all
    // profiles (including disabled patches) could be read successfully.
    fn gc_artwork(&self, saved: Option<(&str, &PatchSet)>) -> Result<(), CoreError> {
        if !self.root.join("artwork").try_exists()? {
            return Ok(());
        }
        let mut keep = BTreeSet::new();
        for id in self.profile_ids()? {
            if let Some((_, patches)) = saved.filter(|(saved_id, _)| *saved_id == id) {
                keep.extend(patches.referenced_artwork_assets());
            } else {
                keep.extend(
                    PatchSet::load_from_file(&self.profile_path(&id)?)?.referenced_artwork_assets(),
                );
            }
        }
        self.artwork_store().gc_unreferenced(&keep)?;
        Ok(())
    }

    pub fn profile_path(&self, id: &str) -> Result<PathBuf, CoreError> {
        validate_profile_id(id)?;
        Ok(self.profiles_dir().join(format!("{id}.json")))
    }

    // Serialize check-and-write operations across stores. Dropping the file releases the lock.
    fn lock(&self) -> Result<File, CoreError> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join(".profiles.lock"))?;
        file.lock()?;
        Ok(file)
    }

    fn read_state(&self) -> Result<Option<AppConfigState>, CoreError> {
        let bytes = match fs::read(self.root.join("state.json")) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let state: AppConfigState = serde_json::from_slice(&bytes)?;
        state.validate()?;
        Ok(Some(state))
    }

    pub fn load_state(&self) -> Result<AppConfigState, CoreError> {
        Ok(self.read_state()?.unwrap_or_default())
    }

    fn write_state(&self, state: &AppConfigState) -> Result<(), CoreError> {
        state.validate()?;
        atomic_write(
            &self.root.join("state.json"),
            &serde_json::to_vec_pretty(state)?,
        )
    }

    pub fn save_state(&self, state: &AppConfigState) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        self.existing_path(&state.active_profile)?;
        self.write_state(state)
    }

    pub fn update_state(
        &self,
        mutate: impl FnOnce(&mut AppConfigState) -> Result<(), CoreError>,
    ) -> Result<AppConfigState, CoreError> {
        let _lock = self.lock()?;
        let mut state = self.load_state()?;
        mutate(&mut state)?;
        self.existing_path(&state.active_profile)?;
        self.write_state(&state)?;
        Ok(state)
    }

    fn profile_ids(&self) -> Result<Vec<String>, CoreError> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(self.profiles_dir())? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && let Some(id) = entry
                    .file_name()
                    .to_str()
                    .and_then(|f| f.strip_suffix(".json"))
                && validate_profile_id(id).is_ok()
            {
                ids.push(id.to_owned());
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn existing_path(&self, id: &str) -> Result<PathBuf, CoreError> {
        let path = self.profile_path(id)?;
        // Require the stored spelling even on case-insensitive filesystems. An
        // alias must never bypass the active-profile check during rename/delete.
        if !self.profile_ids()?.iter().any(|name| name == id) {
            return Err(CoreError::ProfileNotFound(id.to_owned()));
        }
        Ok(path)
    }

    pub fn ensure_initialized(&self) -> Result<AppConfigState, CoreError> {
        let _lock = self.lock()?;
        let saved = self.read_state()?;
        let ids = self.profile_ids()?;
        let mut state = saved.clone().unwrap_or_default();
        if ids.is_empty() {
            // Import once without moving or rewriting the legacy CLI's patches.
            let patches = match PatchSet::load_from_file(&self.root.join("patches.json")) {
                Ok(patches) => patches,
                Err(CoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => PatchSet::default(),
                Err(e) => return Err(e),
            };
            self.write_profile(DEFAULT_ID, &patches, false)?;
            state.active_profile = DEFAULT_ID.to_owned();
        } else if !ids.contains(&state.active_profile) {
            if saved.is_some() {
                return Err(CoreError::ProfileNotFound(state.active_profile));
            }
            state.active_profile = ids[0].clone();
        }
        if saved.as_ref() != Some(&state) {
            self.write_state(&state)?;
        }
        Ok(state)
    }

    pub fn list_profiles(&self) -> Result<Vec<ProfileSummary>, CoreError> {
        let _lock = self.lock()?;
        let active = self.active_profile_id()?;
        self.profile_ids()?
            .into_iter()
            .map(|id| {
                let path = self.profile_path(&id)?;
                let patches = PatchSet::load_from_file(&path)?;
                Ok(ProfileSummary {
                    active: id == active,
                    id,
                    name: patches.name,
                    app_count: patches.apps.len(),
                    enabled_app_count: patches.apps.values().filter(|p| p.enabled).count(),
                    path,
                })
            })
            .collect()
    }

    pub fn active_profile_id(&self) -> Result<String, CoreError> {
        Ok(self.load_state()?.active_profile)
    }

    pub fn set_active_profile(&self, id: &str) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        self.load_profile(id)?;
        let mut state = self.load_state()?;
        state.active_profile = id.to_owned();
        self.write_state(&state)
    }

    pub fn load_profile(&self, id: &str) -> Result<PatchSet, CoreError> {
        PatchSet::load_from_file(&self.existing_path(id)?)
    }

    pub fn load_active_profile(&self) -> Result<PatchSet, CoreError> {
        let _lock = self.lock()?;
        self.load_profile(&self.active_profile_id()?)
    }

    pub fn save_profile(&self, id: &str, patches: &PatchSet) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        self.write_profile(id, patches, true)?;
        self.gc_artwork(Some((id, patches)))
    }

    // Called under the store lock. A broken link also counts as an occupied name.
    fn write_profile(
        &self,
        id: &str,
        patches: &PatchSet,
        overwrite: bool,
    ) -> Result<(), CoreError> {
        let path = self.profile_path(id)?;
        match fs::symlink_metadata(&path) {
            Ok(_) if !overwrite => return Err(CoreError::ProfileAlreadyExists(id.to_owned())),
            Ok(_) => {
                self.existing_path(id)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        patches.save_to_file(&path)
    }

    pub fn create_profile(
        &self,
        id: &str,
        display_name: Option<&str>,
    ) -> Result<PatchSet, CoreError> {
        let _lock = self.lock()?;
        let patches = PatchSet::new(display_name.unwrap_or(id));
        self.write_profile(id, &patches, false)?;
        Ok(patches)
    }

    pub fn clone_profile(
        &self,
        from_id: &str,
        new_id: &str,
        display_name: Option<&str>,
    ) -> Result<PatchSet, CoreError> {
        let _lock = self.lock()?;
        let mut patches = self.load_profile(from_id)?;
        patches.name = display_name.unwrap_or(new_id).to_owned();
        self.write_profile(new_id, &patches, false)?;
        Ok(patches)
    }

    pub fn rename_profile(
        &self,
        old_id: &str,
        new_id: &str,
        new_display_name: Option<&str>,
    ) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        let old_path = self.existing_path(old_id)?;
        let mut patches = PatchSet::load_from_file(&old_path)?;
        if let Some(name) = new_display_name {
            patches.name = name.to_owned();
        }
        if old_id == new_id {
            return patches.save_to_file(&old_path);
        }

        // Keep the old profile available until the state points at the new copy.
        let mut state = self.load_state()?;
        self.write_profile(new_id, &patches, false)?;
        if state.active_profile == old_id {
            state.active_profile = new_id.to_owned();
            if let Err(e) = self.write_state(&state) {
                fs::remove_file(self.profile_path(new_id)?)?;
                return Err(e);
            }
        }
        fs::remove_file(old_path)?;
        Ok(())
    }

    pub fn delete_profile(&self, id: &str) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        let path = self.existing_path(id)?;
        if self.profile_ids()?.len() <= 1 {
            return Err(CoreError::CannotDeleteProfile(
                "cannot remove the last profile".into(),
            ));
        }
        if self.active_profile_id()? == id {
            return Err(CoreError::CannotDeleteProfile(format!(
                "{id} is active, switch to another profile first"
            )));
        }
        fs::remove_file(path)?;
        self.gc_artwork(None)
    }

    pub fn export_profile(&self, id: &str, dest: &Path) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        bundle::export(dest, &self.load_profile(id)?, &self.artwork_store())
    }

    pub fn import_profile(
        &self,
        src: &Path,
        id: &str,
        overwrite: bool,
    ) -> Result<PatchSet, CoreError> {
        validate_profile_id(id)?;
        let bundle::Import { patches, images } = bundle::read(src)?;
        let _lock = self.lock()?;
        let store = self.artwork_store();
        let result = (|| {
            for (hash, format) in patches.referenced_artwork_assets() {
                if let Some(bytes) = images.get(&(hash.clone(), format)) {
                    store.write_verified(&hash, format, bytes)?;
                } else {
                    store.verify_asset(&hash, format)?;
                }
            }
            self.write_profile(id, &patches, overwrite)
        })();
        self.gc_artwork(None)?;
        result?;
        Ok(patches)
    }
}
