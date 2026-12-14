use std::{path::Path, sync::Arc};

pub use smf_core::profile::ArtworkEdit;
use smf_core::{
    AppDetail, ApplyOptions, ApplyPlan, ApplyReport, ArtworkPreview, ArtworkSlot, CoreError,
    PatchSet, ProfileStore, SmfWorkspace, validate_profile_id,
};

use crate::{
    i18n::Strings,
    loader::load_profiles,
    state::{LibrarySnapshot, Profiles},
};

impl Profiles {
    // Keep image decoding, asset verification and grid checks off the UI thread.
    pub fn save_artwork(
        mut self,
        workspace: &SmfWorkspace,
        appid: u32,
        slot: ArtworkSlot,
        edit: ArtworkEdit,
        selected_detail: Option<AppDetail>,
        s: &Strings,
    ) -> Result<(Self, AppDetail), String> {
        let store = &workspace.profiles;
        let id = &self.active_profile_id;
        let mut selected_detail = selected_detail.filter(|d| d.appid == appid);
        if slot.is_icon() && matches!(edit, ArtworkEdit::Set(_)) {
            if selected_detail.is_none() {
                selected_detail = workspace
                    .load_app_detail(appid, &self.patches)
                    .map_err(|e| s.error(&e))?;
            }
            let detail = selected_detail.as_ref().ok_or(s.cache_missing)?;
            if !crate::format::can_modify_artwork(detail, slot) {
                return Err(s.no_icon_hash.into());
            }
        }
        let patches = store
            .edit_active_artwork(id, &self.patches, appid, slot, edit)
            .map_err(|e| s.error(&e))?
            .ok_or(s.profile_changed)?;
        let detail = if let Some(mut detail) = selected_detail {
            // Artwork edits leave the effective VDF and its official artwork unchanged.
            let patch = patches.apps.get(&appid);
            let preview = ArtworkPreview::resolve(
                appid,
                detail.official_artwork,
                &workspace.installation.librarycache_dir,
                detail.effective_metadata.icon.as_deref(),
                detail.active_account,
                patch,
                Some(&store.artwork_store()),
            )
            .map_err(|e| s.error(&e))?;
            detail.patch = patch.cloned();
            detail.artwork = preview.artwork;
            detail.official_artwork = preview.official_artwork;
            detail.active_account = preview.active_account;
            detail.custom_grid = preview.custom_grid;
            detail.pending_artwork_changes = preview.pending_artwork_changes;
            detail
        } else {
            workspace
                .load_app_detail(appid, &patches)
                .map_err(|e| s.error(&e))?
                .ok_or(s.cache_missing)?
        };
        self.set_patches(patches);
        Ok((self, detail))
    }
}

impl LibrarySnapshot {
    // Publish the saved edit in place so the worker never copies the catalog or AppID sets.
    pub fn edit_artwork(&mut self, profiles: Profiles, detail: &AppDetail) {
        self.profiles = profiles;
        self.pending_apply.update_app(detail);
        Arc::make_mut(&mut self.catalog).refresh_artwork_state(detail);
    }
}

pub fn export_filename(id: &str, patches: &PatchSet) -> String {
    if patches.referenced_artwork_assets().is_empty() {
        format!("{id}.json")
    } else {
        format!("{id}.smf.zip")
    }
}

pub fn can_write(steam_pids: &[u32], force: bool) -> bool {
    steam_pids.is_empty() || force
}

// Keep the reviewed plan tied to its original workspace and patch snapshot.
// The core checks for running Steam again immediately before its own write pass.
pub fn apply_reviewed(
    s: &Strings,
    workspace: &SmfWorkspace,
    patches: &PatchSet,
    reviewed: &ApplyPlan,
    options: &ApplyOptions,
) -> Result<ApplyReport, String> {
    if reviewed.is_empty() {
        return Err(s.nothing_to_apply.into());
    }
    if workspace
        .profiles
        .load_active_profile()
        .map_err(|e| s.error(&e))?
        != *patches
        || workspace.plan_apply(patches).map_err(|e| s.error(&e))? != *reviewed
    {
        return Err(s.stale_diff.into());
    }
    workspace
        .apply_patches(patches, options)
        .map_err(|e| s.error(&e))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileAction {
    Create,
    Switch(String),
    Clone(String),
    Rename(String),
    Delete(String),
    Export(String),
    Import,
}

impl ProfileAction {
    pub fn title(&self, s: &Strings) -> &'static str {
        match self {
            Self::Create => s.create,
            Self::Switch(_) => s.switch,
            Self::Clone(_) => s.clone_profile,
            Self::Rename(_) => s.rename,
            Self::Delete(_) => s.confirm_delete,
            Self::Export(_) => s.export,
            Self::Import => s.import,
        }
    }

    pub fn execute(
        &self,
        s: &Strings,
        store: &ProfileStore,
        id: &str,
        name: &str,
        file: &str,
        overwrite: bool,
    ) -> Result<Profiles, String> {
        let name = (!name.trim().is_empty()).then_some(name);
        if matches!(
            self,
            Self::Create | Self::Clone(_) | Self::Rename(_) | Self::Import
        ) {
            validate_profile_id(id).map_err(|e| s.error(&e))?;
        }
        if matches!(self, Self::Export(_) | Self::Import) && file.trim().is_empty() {
            return Err(s.file_required.into());
        }
        let path = Path::new(file);
        let result = match self {
            Self::Create => store.create_profile(id, name).map(|_| ()),
            Self::Switch(source) => {
                return load_profiles(store, Some(source.clone())).map_err(|e| s.error(&e));
            }
            Self::Clone(source) => store.clone_profile(source, id, name).map(|_| ()),
            Self::Rename(source) => store.rename_profile(source, id, name),
            Self::Delete(source) => store.delete_profile(source),
            Self::Export(source) => {
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vdf"))
                {
                    return Err(s.export_vdf_error.into());
                }
                match store.export_profile(source, path) {
                    Err(CoreError::InvalidSetting(message))
                        if message.contains("managed artwork") =>
                    {
                        return Err(s.bundle_required.into());
                    }
                    result => result,
                }
            }
            Self::Import => store.import_profile(path, id, overwrite).map(|_| ()),
        };
        result.map_err(|e| s.error(&e))?;
        load_profiles(store, None).map_err(|e| s.error(&e))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::i18n::EN;
    use smf_core::PatchValue;
    use tempfile::tempdir;

    // A synthetic one-pixel RGB image, decoded and validated by smf-core.
    pub const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 80, 204, 13, 0,
        3, 197, 1, 111, 15, 203, 15, 77, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    #[test]
    fn managed_artwork_requires_a_bundle_and_survives_import_into_an_empty_store() {
        use std::fs;
        let root = tempdir().unwrap();
        let store = ProfileStore::open(root.path().join("source")).unwrap();
        store.ensure_initialized().unwrap();
        let mut patches = store.create_profile("demo", None).unwrap();
        patches.set_field(87, ["name"], PatchValue::String("Demo".into()));
        store.save_profile("demo", &patches).unwrap();
        assert_eq!(export_filename("demo", &patches), "demo.json");
        let source = root.path().join("input.png");
        fs::write(&source, PNG).unwrap();
        store
            .set_artwork_from_file("demo", 87, ArtworkSlot::Hero, &source)
            .unwrap();
        let patches = store.load_profile("demo").unwrap();
        let filename = export_filename("demo", &patches);
        assert_eq!(filename, "demo.smf.zip");
        let export = |file: &Path| {
            ProfileAction::Export("demo".into()).execute(
                &EN,
                &store,
                "",
                "",
                file.to_str().unwrap(),
                false,
            )
        };
        let json = root.path().join("demo.json");
        assert_eq!(export(&json).err().unwrap(), EN.bundle_required);
        assert!(!json.exists());
        let bundle = root.path().join(filename);
        export(&bundle).unwrap();
        assert!(fs::read(&bundle).unwrap().starts_with(b"PK\x03\x04"));
        let destination = ProfileStore::open(root.path().join("target")).unwrap();
        destination.ensure_initialized().unwrap();
        let imported = ProfileAction::Import
            .execute(
                &EN,
                &destination,
                "default",
                "",
                bundle.to_str().unwrap(),
                true,
            )
            .unwrap();
        assert_eq!(*imported.patches, patches);
        let (hash, format) = imported
            .patches
            .referenced_artwork_assets()
            .pop_first()
            .unwrap();
        let asset = destination
            .artwork_store()
            .verify_asset(&hash, format)
            .unwrap();
        assert_eq!(fs::read(asset).unwrap(), PNG);
    }

    #[test]
    fn steam_requires_explicit_force_and_backup_defaults_on() {
        assert!(can_write(&[], false));
        assert!(!can_write(&[12], false));
        assert!(can_write(&[12], true));
        let options = ApplyOptions::default();
        assert!(options.create_backup);
        assert!(!options.compact_strings);
        assert!(!options.force_while_steam_running);
    }

    #[test]
    fn profile_manager_handles_validation_switch_rename_and_delete_guards() {
        use ProfileAction::*;
        let root = tempdir().unwrap();
        let store = ProfileStore::open(root.path()).unwrap();
        store.ensure_initialized().unwrap();
        let run =
            |action: ProfileAction, id, name| action.execute(&EN, &store, id, name, "", false);
        assert!(
            run(Delete("default".into()), "", "")
                .err()
                .unwrap()
                .contains("last")
        );
        assert!(
            run(Create, "../demo", "")
                .err()
                .unwrap()
                .contains("invalid")
        );
        assert_eq!(run(Create, "demo", "Demo").unwrap().summaries.len(), 2);
        assert!(run(Create, "demo", "").err().unwrap().contains("exists"));
        assert_eq!(
            run(Switch("demo".into()), "", "")
                .unwrap()
                .active_profile_id,
            "demo"
        );
        assert!(
            run(Delete("demo".into()), "", "")
                .err()
                .unwrap()
                .contains("active")
        );
        let profiles = run(Rename("demo".into()), "new", "New").unwrap();
        assert_eq!(profiles.active_profile_id, "new");
        assert_eq!(profiles.patches.name, "New");
        assert_eq!(
            run(Rename("new".into()), "new", "Another")
                .unwrap()
                .patches
                .name,
            "Another"
        );
        assert_eq!(
            run(Delete("default".into()), "", "")
                .unwrap()
                .summaries
                .len(),
            1
        );
    }

    #[test]
    fn clone_export_import_reload_active_profile_and_honor_overwrite() {
        use ProfileAction::*;
        let root = tempdir().unwrap();
        let store = ProfileStore::open(root.path()).unwrap();
        store.ensure_initialized().unwrap();
        let mut data = store.load_active_profile().unwrap();
        data.set_field(1, ["a"], PatchValue::Int32(-1));
        store.save_profile("default", &data).unwrap();
        let dest = root.path().join("copy.json");
        let file = dest.to_str().unwrap();
        Clone("default".into())
            .execute(&EN, &store, "demo", "Example", "", false)
            .unwrap();
        Export("demo".into())
            .execute(&EN, &store, "", "", file, false)
            .unwrap();
        assert!(
            Import
                .execute(&EN, &store, "default", "", file, false)
                .is_err()
        );
        let profiles = Import
            .execute(&EN, &store, "default", "", file, true)
            .unwrap();
        assert_eq!(profiles.patches.name, "Example");
        assert_eq!(profiles.patches.apps, data.apps);
        assert!(
            profiles
                .summaries
                .iter()
                .all(|item| item.enabled_app_count == 1)
        );
        let vdf = root.path().join("appinfo_00.vdf");
        assert!(
            Export("demo".into())
                .execute(&EN, &store, "", "", vdf.to_str().unwrap(), false)
                .is_err()
        );
        assert!(!vdf.exists());
    }
}
