use std::path::Path;

use smf_core::{
    ApplyOptions, ApplyPlan, ApplyReport, PatchSet, ProfileStore, SmfWorkspace, validate_profile_id,
};

use crate::{loader::load_profiles, state::Profiles};

pub fn can_write(steam_pids: &[u32], force: bool) -> bool {
    steam_pids.is_empty() || force
}

// Keep the reviewed plan tied to its original workspace and patch snapshot.
// The core checks for running Steam again immediately before its own write pass.
pub fn apply_reviewed(
    workspace: &SmfWorkspace,
    patches: &PatchSet,
    reviewed: &ApplyPlan,
    options: &ApplyOptions,
) -> Result<ApplyReport, String> {
    if reviewed.is_empty() {
        return Err("There are no changes to apply.".into());
    }
    if workspace
        .profiles
        .load_active_profile()
        .map_err(|e| e.to_string())?
        != *patches
        || workspace.plan_apply(patches).map_err(|e| e.to_string())? != *reviewed
    {
        return Err("The profile or Steam data changed. Reload and review the new diff.".into());
    }
    workspace
        .apply_patches(patches, options)
        .map_err(|e| e.to_string())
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
    pub fn title(&self) -> &'static str {
        match self {
            Self::Create => "Create",
            Self::Switch(_) => "Switch",
            Self::Clone(_) => "Clone",
            Self::Rename(_) => "Rename",
            Self::Delete(_) => "Confirm Delete",
            Self::Export(_) => "Export",
            Self::Import => "Import",
        }
    }

    pub fn execute(
        &self,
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
            validate_profile_id(id).map_err(|e| e.to_string())?;
        }
        if matches!(self, Self::Export(_) | Self::Import) && file.trim().is_empty() {
            return Err("Enter a profile file path.".into());
        }
        let path = Path::new(file);
        let result = match self {
            Self::Create => store.create_profile(id, name).map(|_| ()),
            Self::Switch(source) => {
                return load_profiles(store, Some(source.clone())).map_err(|e| e.to_string());
            }
            Self::Clone(source) => store.clone_profile(source, id, name).map(|_| ()),
            Self::Rename(source) => store.rename_profile(source, id, name),
            Self::Delete(source) => store.delete_profile(source),
            Self::Export(source) => {
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vdf"))
                {
                    return Err(
                        "Choose a JSON file for export. Steam VDF files cannot be export targets."
                            .into(),
                    );
                }
                store.export_profile(source, path)
            }
            Self::Import => store.import_profile(path, id, overwrite).map(|_| ()),
        };
        result.map_err(|e| e.to_string())?;
        load_profiles(store, None).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smf_core::PatchValue;
    use tempfile::tempdir;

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
        let run = |action: ProfileAction, id, name| action.execute(&store, id, name, "", false);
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
            .execute(&store, "demo", "Example", "", false)
            .unwrap();
        Export("demo".into())
            .execute(&store, "", "", file, false)
            .unwrap();
        assert!(Import.execute(&store, "default", "", file, false).is_err());
        let profiles = Import.execute(&store, "default", "", file, true).unwrap();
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
                .execute(&store, "", "", vdf.to_str().unwrap(), false)
                .is_err()
        );
        assert!(!vdf.exists());
    }
}
