use crate::i18n::Strings;
use std::{collections::BTreeSet, ops::Range, sync::Arc};

use smf_core::{
    AppCatalog, AppCatalogEntry, AppDetail, AppInfoVersion, ApplyPlan, ArtworkPreview,
    CatalogFilter, CatalogSort, PatchSet, ProfileStore, ProfileSummary, SmfWorkspace, SteamAccount,
    SteamInstallation, apply_app_patch, diff_vdf, extract_metadata, resolve_app_artwork,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum DetailTab {
    #[default]
    Overview,
    Metadata,
    LaunchMenu,
    RawVdf,
    PendingDiff,
}

impl DetailTab {
    pub const ALL: [Self; 5] = [
        Self::Overview,
        Self::Metadata,
        Self::LaunchMenu,
        Self::RawVdf,
        Self::PendingDiff,
    ];
}

#[derive(Clone)]
pub struct Profiles {
    pub summaries: Vec<ProfileSummary>,
    pub active_profile_id: String,
    pub patches: Arc<PatchSet>,
}

impl Profiles {
    pub fn with_pending_apply(self, workspace: &SmfWorkspace) -> ProfileUpdate {
        ProfileUpdate {
            pending_apply: PendingApplyState::from_workspace(workspace, &self.patches),
            profiles: self,
        }
    }

    pub fn set_patches(&mut self, patches: PatchSet) {
        if let Some(summary) = self
            .summaries
            .iter_mut()
            .find(|s| s.id == self.active_profile_id)
        {
            summary.app_count = patches.apps.len();
            summary.enabled_app_count = patches.apps.values().filter(|p| p.enabled).count();
        }
        self.patches = Arc::new(patches);
    }

    pub fn ensure_current(&self, store: &ProfileStore, s: &Strings) -> Result<(), String> {
        let id = &self.active_profile_id;
        if store.active_profile_id().map_err(|e| s.error(&e))? != *id
            || store.load_profile(id).map_err(|e| s.error(&e))? != *self.patches
        {
            return Err(s.profile_changed.into());
        }
        Ok(())
    }
}

pub struct ProfileUpdate {
    pub profiles: Profiles,
    pub pending_apply: PendingApplyState,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingApplyState {
    pub pending_apps: BTreeSet<u32>,
    pub unchanged_apps: BTreeSet<u32>,
    pub skipped_apps: BTreeSet<u32>,
}

impl PendingApplyState {
    pub fn from_plan(plan: &ApplyPlan) -> Self {
        // Match ApplyPlan::total_changed_apps even when VDF and several slots change together.
        let pending_apps = plan
            .shards
            .values()
            .flat_map(|shard| &shard.apps)
            .chain(&plan.monolithic_apps)
            .map(|app| app.appid)
            .chain(plan.artwork_changes.iter().map(|change| change.appid))
            .collect();
        Self {
            pending_apps,
            unchanged_apps: plan.unchanged_apps.iter().copied().collect(),
            skipped_apps: plan.skipped_missing_apps.iter().copied().collect(),
        }
    }

    pub fn from_workspace(workspace: &SmfWorkspace, patches: &PatchSet) -> Self {
        match workspace.plan_apply(patches) {
            Ok(plan) => Self::from_plan(&plan),
            // Keep the library usable and point users to Apply for the planning error.
            Err(_) => Self {
                pending_apps: patches
                    .apps
                    .values()
                    .filter(|patch| patch.enabled && patch.patch_count() > 0)
                    .map(|patch| patch.appid)
                    .collect(),
                ..Self::default()
            },
        }
    }

    pub fn update_app(&mut self, detail: &AppDetail) {
        let id = detail.appid;
        self.pending_apps.remove(&id);
        self.unchanged_apps.remove(&id);
        self.skipped_apps.remove(&id);
        if detail.patch.as_ref().is_some_and(|patch| patch.enabled) {
            if !detail.pending_changes.is_empty() || !detail.pending_artwork_changes.is_empty() {
                self.pending_apps.insert(id);
            } else {
                self.unchanged_apps.insert(id);
            }
        }
    }

    pub fn pending_count(&self) -> usize {
        self.pending_apps.len()
    }

    pub fn unchanged_count(&self) -> usize {
        self.unchanged_apps.len()
    }

    pub fn skipped_count(&self) -> usize {
        self.skipped_apps.len()
    }
}

#[derive(Clone)]
pub struct LibrarySnapshot {
    pub workspace: Arc<SmfWorkspace>,
    pub profiles: Profiles,
    pub pending_apply: PendingApplyState,
    pub catalog: Arc<AppCatalog>,
    pub accounts: Vec<SteamAccount>,
}

#[derive(Clone, Copy)]
pub enum Loading {
    Scan,
    SwitchProfile,
    Artwork,
}

pub struct GuiState {
    pub library: Option<LibrarySnapshot>,
    pub discovered_installations: Vec<SteamInstallation>,
    pub filter: CatalogFilter,
    // Indices into the immutable, AppID-ordered catalog. Rendering a row is O(1).
    filtered: Vec<usize>,
    app_types: Vec<String>,
    pub selected_appid: Option<u32>,
    pub selected_detail: Option<AppDetail>,
    pub active_tab: DetailTab,
    pub launch_current_platform_only: bool,
    pub steam_pids: Vec<u32>,
    pub loading: Option<Loading>,
    pub error_message: Option<smf_core::CoreError>,
    pub detail_error: Option<String>,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            library: None,
            discovered_installations: Vec::new(),
            filter: CatalogFilter {
                launchable_only: true,
                sort_by: CatalogSort::NameAsc,
                ..Default::default()
            },
            filtered: Vec::new(),
            app_types: Vec::new(),
            selected_appid: None,
            selected_detail: None,
            active_tab: DetailTab::default(),
            launch_current_platform_only: false,
            steam_pids: Vec::new(),
            loading: None,
            error_message: None,
            detail_error: None,
        }
    }
}

impl GuiState {
    /// Prepare the preview before publishing a new profile. A rejected VDF path or
    /// failed atomic save must leave both the visible snapshot and draft intact.
    pub fn mutate_active_profile(
        &mut self,
        s: &Strings,
        edit: impl FnOnce(&mut PatchSet, &AppDetail) -> Result<(), String>,
    ) -> Result<bool, String> {
        if self.loading.is_some() {
            return Err(s.loading_wait.into());
        }
        let library = self.library.as_mut().ok_or(s.no_library)?;
        let detail = self.selected_detail.as_mut().ok_or(s.choose_app)?;
        let profiles = &mut library.profiles;
        let mut updated = (*profiles.patches).clone();
        edit(&mut updated, detail)?;
        if updated == *profiles.patches {
            return Ok(false);
        }

        let patch = updated.apps.get(&detail.appid);
        let mut effective = detail.raw_vdf.clone();
        if let Some(patch) = patch {
            apply_app_patch(&mut effective, patch).map_err(|e| s.error(&e))?;
        }
        let workspace = &library.workspace;
        let store = &workspace.profiles;
        let id = &profiles.active_profile_id;
        profiles.ensure_current(store, s)?;
        let official = resolve_app_artwork(
            &workspace.installation.librarycache_dir,
            detail.appid,
            &effective,
            &workspace
                .preferred_languages
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        let effective_metadata = extract_metadata(detail.appid, &effective);
        let preview = ArtworkPreview::resolve(
            detail.appid,
            official,
            &workspace.installation.librarycache_dir,
            effective_metadata.icon.as_deref(),
            detail.active_account.clone(),
            patch,
            Some(&store.artwork_store()),
        )
        .map_err(|e| s.error(&e))?;
        store
            .save_profile(id, &updated)
            .map_err(|e| format!("{} {id}. {}", s.profile_save_error, s.error(&e)))?;

        detail.patch = patch.cloned();
        detail.pending_changes = diff_vdf(&detail.raw_vdf, &effective);
        detail.effective_metadata = effective_metadata;
        detail.artwork = preview.artwork;
        detail.official_artwork = preview.official_artwork;
        detail.custom_grid = preview.custom_grid;
        detail.pending_artwork_changes = preview.pending_artwork_changes;
        detail.effective_vdf = effective;
        library.pending_apply.update_app(detail);
        Arc::make_mut(&mut library.catalog).refresh_artwork_state(detail);
        profiles.set_patches(updated);
        self.refilter(false);
        Ok(true)
    }

    pub fn start_loading(&mut self, loading: Loading) {
        self.loading = Some(loading);
        self.error_message = None;
    }

    pub fn load_failed(&mut self, message: smf_core::CoreError) {
        // A failed reload or profile switch leaves the last usable snapshot intact.
        self.loading = None;
        self.error_message = Some(message);
    }

    pub fn set_library(&mut self, snapshot: LibrarySnapshot) {
        if self.installation() != Some(&snapshot.workspace.installation) {
            self.selected_appid = None;
        }
        self.library = Some(snapshot);
        self.refresh_app_types();
        self.finish_loading();
    }

    pub fn finish_artwork(&mut self, profiles: Profiles, detail: AppDetail) {
        self.loading = None;
        let Some(library) = &mut self.library else {
            return;
        };
        library.edit_artwork(profiles, &detail);
        // Only patch-based filtering and ordering can change after an artwork edit.
        if self.filter.modified_only || self.filter.sort_by == CatalogSort::ModifiedFirst {
            self.refilter(false);
        }
        // A new selection made during ingestion owns its own detail task and drafts.
        if self.selected_appid == Some(detail.appid) {
            self.selected_detail = Some(detail);
            self.detail_error = None;
        }
    }

    fn refresh_app_types(&mut self) {
        self.app_types = self.library.as_ref().map_or_else(Vec::new, |library| {
            library
                .catalog
                .distinct_app_types_for(self.filter.launchable_only)
        });
        if self
            .filter
            .app_type
            .as_ref()
            .is_some_and(|t| !self.app_types.contains(t))
        {
            self.filter.app_type = None;
        }
    }

    /// Returns whether the active profile changed and its detail needs reloading.
    pub fn set_profiles(&mut self, update: ProfileUpdate) -> bool {
        let Some(library) = &mut self.library else {
            return false;
        };
        let profiles = update.profiles;
        library.pending_apply = update.pending_apply;
        if library.profiles.active_profile_id == profiles.active_profile_id
            && library.profiles.patches == profiles.patches
        {
            // A manager action on another profile must preserve the open app's drafts.
            library.profiles.summaries = profiles.summaries;
            self.loading = None;
            return false;
        }
        Arc::make_mut(&mut library.catalog).refresh_patch_states(&profiles.patches);
        library.profiles = profiles;
        self.finish_loading();
        true
    }

    fn finish_loading(&mut self) {
        self.loading = None;
        self.error_message = None;
        self.selected_detail = None;
        self.detail_error = None;
        self.refilter(true);
    }

    pub fn installation(&self) -> Option<&SteamInstallation> {
        self.library.as_ref().map(|l| &l.workspace.installation)
    }

    pub fn appinfo_version(&self) -> Option<AppInfoVersion> {
        self.library.as_ref().map(|l| l.workspace.store.version())
    }

    pub fn distinct_app_types(&self) -> &[String] {
        &self.app_types
    }

    pub fn show_hidden(&self) -> bool {
        !self.filter.launchable_only
    }

    pub fn visible_total_count(&self) -> usize {
        self.library.as_ref().map_or(0, |library| {
            if self.filter.launchable_only {
                library.catalog.launchable_count()
            } else {
                library.catalog.entries().len()
            }
        })
    }

    pub fn hidden_count(&self) -> usize {
        self.library
            .as_ref()
            .map_or(0, |l| l.catalog.hidden_count())
    }

    pub fn filtered_entries(&self) -> impl ExactSizeIterator<Item = &AppCatalogEntry> {
        self.filtered_range(0..self.filtered.len())
    }

    pub fn filtered_range(
        &self,
        range: Range<usize>,
    ) -> impl ExactSizeIterator<Item = &AppCatalogEntry> {
        let entries = self
            .library
            .as_ref()
            .map_or(&[][..], |l| l.catalog.entries());
        let end = range.end.min(self.filtered.len());
        self.filtered[range.start.min(end)..end]
            .iter()
            .map(move |&i| &entries[i])
    }

    fn refilter(&mut self, prefer_installed: bool) {
        let Some(library) = &self.library else { return };
        self.filtered = library.catalog.filter_indices(&self.filter);
        if self
            .selected_appid
            .is_some_and(|id| self.filtered_entries().any(|e| e.appid == id))
        {
            return;
        }
        let preferred = if prefer_installed {
            self.filtered_entries().find(|e| e.installed)
        } else {
            None
        };
        self.selected_appid = preferred
            .or_else(|| self.filtered_entries().next())
            .map(|e| e.appid);
        self.selected_detail = None;
        self.detail_error = None;
    }

    pub fn select_app(&mut self, appid: u32) {
        if self.filtered_entries().any(|e| e.appid == appid) {
            self.selected_appid = Some(appid);
            self.selected_detail = None;
            self.detail_error = None;
        }
    }

    pub fn set_query(&mut self, query: &str) {
        self.filter.query = (!query.trim().is_empty()).then(|| query.trim().to_owned());
        self.refilter(false);
    }

    pub fn toggle_installed_only(&mut self) {
        self.filter.installed_only = !self.filter.installed_only;
        self.refilter(false);
    }

    pub fn toggle_modified_only(&mut self) {
        self.filter.modified_only = !self.filter.modified_only;
        self.refilter(false);
    }

    pub fn toggle_show_hidden(&mut self) {
        self.filter.launchable_only = !self.filter.launchable_only;
        self.refresh_app_types();
        self.refilter(false);
    }

    pub fn set_app_type(&mut self, app_type: Option<String>) {
        self.filter.app_type = app_type;
        self.refilter(false);
    }

    pub fn set_sort(&mut self, sort: CatalogSort) {
        self.filter.sort_by = sort;
        self.refilter(false);
    }

    pub fn select_tab(&mut self, tab: DetailTab) {
        self.active_tab = tab;
    }
}

#[cfg(test)]
mod tests;
