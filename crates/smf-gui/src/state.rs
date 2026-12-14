use std::sync::Arc;

use smf_core::{
    AppCatalog, AppCatalogEntry, AppDetail, CatalogFilter, CatalogSort, PatchSet, ProfileSummary,
    SmfWorkspace, SteamInstallation,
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

pub struct Profiles {
    pub summaries: Vec<ProfileSummary>,
    pub active_profile_id: String,
    pub patches: Arc<PatchSet>,
}

pub struct LibrarySnapshot {
    pub workspace: Arc<SmfWorkspace>,
    pub profiles: Profiles,
    pub catalog: AppCatalog,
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
    pub steam_pids: Vec<u32>,
    pub loading: bool,
    pub status_message: Option<String>,
    pub error_message: Option<String>,
    pub detail_error: Option<String>,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            library: None,
            discovered_installations: Vec::new(),
            filter: CatalogFilter {
                sort_by: CatalogSort::NameAsc,
                ..Default::default()
            },
            filtered: Vec::new(),
            app_types: Vec::new(),
            selected_appid: None,
            selected_detail: None,
            active_tab: DetailTab::default(),
            steam_pids: Vec::new(),
            loading: false,
            status_message: None,
            error_message: None,
            detail_error: None,
        }
    }
}

impl GuiState {
    pub fn start_loading(&mut self, message: &str) {
        self.loading = true;
        self.status_message = Some(message.into());
        self.error_message = None;
    }

    pub fn load_failed(&mut self, message: String) {
        // A failed reload or profile switch leaves the last usable snapshot intact.
        self.loading = false;
        self.status_message = None;
        self.error_message = Some(message);
    }

    pub fn set_library(&mut self, snapshot: LibrarySnapshot) {
        self.app_types = snapshot.catalog.distinct_app_types();
        if self
            .filter
            .app_type
            .as_ref()
            .is_some_and(|t| !self.app_types.contains(t))
        {
            self.filter.app_type = None;
        }
        if self.installation() != Some(&snapshot.workspace.installation) {
            self.selected_appid = None;
        }
        self.library = Some(snapshot);
        self.finish_loading();
    }

    pub fn set_profiles(&mut self, profiles: Profiles) {
        if let Some(library) = &mut self.library {
            library.catalog.refresh_patch_states(&profiles.patches);
            library.profiles = profiles;
        }
        self.finish_loading();
    }

    fn finish_loading(&mut self) {
        self.loading = false;
        self.status_message = None;
        self.error_message = None;
        self.selected_detail = None;
        self.detail_error = None;
        self.refilter(true);
    }

    pub fn installation(&self) -> Option<&SteamInstallation> {
        self.library.as_ref().map(|l| &l.workspace.installation)
    }

    pub fn distinct_app_types(&self) -> &[String] {
        &self.app_types
    }

    pub fn filtered_entries(&self) -> impl ExactSizeIterator<Item = &AppCatalogEntry> {
        let entries = self
            .library
            .as_ref()
            .map_or(&[][..], |l| l.catalog.entries());
        self.filtered.iter().map(move |&i| &entries[i])
    }

    fn refilter(&mut self, prefer_installed: bool) {
        let Some(library) = &self.library else { return };
        let entries = library.catalog.entries();
        let matches = library.catalog.filter(&self.filter);
        self.filtered.clear();
        self.filtered.extend(matches.iter().map(|entry| {
            entries
                .binary_search_by_key(&entry.appid, |e| e.appid)
                .expect("filtered entry belongs to catalog")
        }));

        if matches.iter().any(|e| Some(e.appid) == self.selected_appid) {
            return;
        }
        self.selected_appid = matches
            .iter()
            .find(|e| prefer_installed && e.installed)
            .or(matches.first())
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
