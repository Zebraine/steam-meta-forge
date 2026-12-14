use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    AppDetail, AppInfoStore, AppPatch, ArtworkPatch, ArtworkSlot, CoreError, ManagedArtworkStore,
    PatchSet, SteamLibraryIndex, V42Store, VdfMap, VdfValue,
    artwork::slot_change,
    icon_target_path,
    metadata::{company, dlc_links, launch_maps},
    patch::patched_vdf,
    resolve_app_icon,
};

const LAUNCHABLE_TYPES: &[&str] = &["game", "application", "tool", "demo", "beta", "mod"];

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchState {
    None,
    Enabled,
    Pending,
    Disabled,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct AppDlcInfo {
    pub appid: u32,
    pub name: Option<String>,
    pub localized_name: Option<String>,
}

impl AppDlcInfo {
    pub fn display_name(&self) -> Option<&str> {
        self.localized_name.as_deref().or(self.name.as_deref())
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct AppCatalogEntry {
    pub appid: u32,
    pub shard: Option<u8>,
    pub name: Option<String>,
    pub localized_name: Option<String>,
    pub sort_as: Option<String>,
    pub app_type: Option<String>,
    pub parent_appid: Option<u32>,
    pub has_launch_entries: bool,
    pub launchable: bool,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub oslist: Option<String>,
    pub icon_path: Option<PathBuf>,
    #[serde(skip)]
    official_icon_path: Option<PathBuf>,
    #[serde(skip)]
    icon_hash: Option<String>,
    #[serde(skip)]
    search_text: String,
    #[serde(skip)]
    sort_name: String,
    pub installed: bool,
    pub size_on_disk: Option<u64>,
    pub patch_state: PatchState,
    pub patch_op_count: usize,
}

impl AppCatalogEntry {
    // A metadata override can also replace common.icon. Project just that field
    // when switching profiles without keeping every app's full VDF in the list.
    fn icon_target(&self, cache: &Path, patch: &AppPatch) -> Option<PathBuf> {
        let path = &["appinfo", "common", "icon"];
        if patch.ops.is_empty() {
            return icon_target_path(cache, self.appid, self.icon_hash.as_deref());
        }
        let mut raw = VdfMap::new();
        if let Some(hash) = &self.icon_hash {
            raw.set_path(path, VdfValue::String(hash.clone())).ok()?;
        }
        let updated = patched_vdf(&raw, patch).ok()?.unwrap_or(raw);
        icon_target_path(
            cache,
            self.appid,
            updated.get_path(path).and_then(VdfValue::as_str),
        )
    }

    fn update_patch_state(
        &mut self,
        patch: Option<&AppPatch>,
        pending: impl FnOnce(&AppPatch) -> bool,
    ) {
        self.patch_op_count = patch.map_or(0, AppPatch::patch_count);
        self.patch_state = match patch {
            None => PatchState::None,
            Some(patch) if !patch.enabled => PatchState::Disabled,
            Some(patch) if !patch.artwork.is_empty() && pending(patch) => PatchState::Pending,
            Some(_) => PatchState::Enabled,
        };
    }

    pub fn display_name(&self) -> Option<&str> {
        self.localized_name.as_deref().or(self.name.as_deref())
    }

    fn cache_search_keys(&mut self) {
        // VDF strings cannot contain NUL, so a match cannot span adjacent fields.
        self.search_text = [
            &self.appid.to_string(),
            self.name.as_deref().unwrap_or_default(),
            self.localized_name.as_deref().unwrap_or_default(),
            self.sort_as.as_deref().unwrap_or_default(),
            self.developer.as_deref().unwrap_or_default(),
            self.publisher.as_deref().unwrap_or_default(),
        ]
        .join("\0")
        .to_lowercase();
        self.sort_name = self.display_name().unwrap_or_default().to_lowercase();
    }

    fn matches_query(&self, query: &str) -> bool {
        !query.contains('\0') && self.search_text.contains(query)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogSort {
    NameAsc,
    #[default]
    AppIdAsc,
    ModifiedFirst,
    InstalledFirst,
}

#[derive(Clone, Debug, Default)]
pub struct CatalogFilter {
    pub query: Option<String>,
    pub app_type: Option<String>,
    pub installed_only: bool,
    pub modified_only: bool,
    pub launchable_only: bool,
    pub sort_by: CatalogSort,
}

#[derive(Clone, Debug)]
pub struct AppCatalog {
    // AppID order is invariant. Sorting a filtered view never changes this vector.
    entries: Vec<AppCatalogEntry>,
    dlcs_by_parent: BTreeMap<u32, BTreeSet<u32>>,
    launchable_count: usize,
    grid_dir: Option<PathBuf>,
    librarycache_dir: Option<PathBuf>,
    artwork_store: Option<ManagedArtworkStore>,
}

impl AppCatalog {
    pub fn load(
        store: &V42Store,
        patches: &PatchSet,
        library: Option<&SteamLibraryIndex>,
        librarycache_dir: Option<&Path>,
        preferred_langs: &[&str],
    ) -> Result<Self, CoreError> {
        Self::load_store(
            &AppInfoStore::V42(store.clone()),
            patches,
            library,
            librarycache_dir,
            preferred_langs,
        )
    }

    pub fn load_store(
        store: &AppInfoStore,
        patches: &PatchSet,
        library: Option<&SteamLibraryIndex>,
        librarycache_dir: Option<&Path>,
        preferred_langs: &[&str],
    ) -> Result<Self, CoreError> {
        Self::load_store_with_context(
            store,
            patches,
            library,
            librarycache_dir,
            preferred_langs,
            None,
            None,
        )
    }

    pub fn load_store_with_context(
        store: &AppInfoStore,
        patches: &PatchSet,
        library: Option<&SteamLibraryIndex>,
        librarycache_dir: Option<&Path>,
        preferred_langs: &[&str],
        artwork_store: Option<ManagedArtworkStore>,
        grid_dir: Option<PathBuf>,
    ) -> Result<Self, CoreError> {
        patches.validate()?;
        let projected = store.map_apps_parallel(|context, vdf| {
            let appid = context.info.appid;
            // Project only list fields. Full launch entries and artwork belong to detail.
            let common = vdf
                .get_path(&["appinfo", "common"])
                .and_then(VdfValue::as_map);
            let text = |key| common?.get(key)?.as_str();
            let app_type = text("type");
            let links = dlc_links(&vdf);
            let names = common
                .and_then(|m| m.get("name_localized"))
                .and_then(VdfValue::as_map);
            let localized_name = preferred_langs
                .iter()
                .find_map(|lang| names?.get_ignore_ascii_case(lang)?.as_str());
            let size_on_disk = library.and_then(|index| index.size_on_disk(appid));
            let has_launch_entries = launch_maps(&vdf).any(|(_, launch)| {
                launch
                    .get("executable")
                    .and_then(VdfValue::as_str)
                    .is_some_and(|exe| !exe.trim().is_empty())
            });
            let icon_hash = text("icon");
            let official_icon_path =
                librarycache_dir.and_then(|dir| resolve_app_icon(dir, appid, icon_hash));
            let mut entry = AppCatalogEntry {
                appid,
                shard: context.shard,
                name: text("name").map(str::to_owned),
                localized_name: localized_name.map(str::to_owned),
                sort_as: text("sort_as").map(str::to_owned),
                app_type: app_type.map(str::to_owned),
                parent_appid: links.parent_appid,
                has_launch_entries,
                launchable: false,
                developer: company(&vdf, "developer").map(str::to_owned),
                publisher: company(&vdf, "publisher").map(str::to_owned),
                oslist: text("oslist").map(str::to_owned),
                icon_path: official_icon_path.clone(),
                official_icon_path,
                icon_hash: icon_hash.map(str::to_owned),
                search_text: String::new(),
                sort_name: String::new(),
                installed: size_on_disk.is_some(),
                size_on_disk,
                patch_state: PatchState::None,
                patch_op_count: 0,
            };
            entry.launchable = has_launch_entries
                && entry.display_name().is_some_and(|s| !s.trim().is_empty())
                && entry.app_type.as_deref().is_some_and(|kind| {
                    LAUNCHABLE_TYPES
                        .iter()
                        .any(|t| kind.eq_ignore_ascii_case(t))
                });
            entry.cache_search_keys();
            Ok((entry, links))
        })?;

        let mut entries = Vec::with_capacity(projected.len());
        let mut dlcs_by_parent = BTreeMap::<u32, BTreeSet<u32>>::new();
        let mut add_dlc = |parent, dlc| {
            if parent != dlc {
                dlcs_by_parent.entry(parent).or_default().insert(dlc);
            }
        };
        let mut launchable_count = 0;
        for (entry, links) in projected {
            // A parent alone can also identify a demo, config or soundtrack.
            if let Some(parent) = links.parent_appid
                && match entry.app_type.as_deref() {
                    Some(kind) => kind.eq_ignore_ascii_case("dlc"),
                    None => links.dlc_for_appid == Some(parent),
                }
            {
                add_dlc(parent, entry.appid);
            }
            for dlc in links.list_of_dlc {
                add_dlc(entry.appid, dlc);
            }
            launchable_count += usize::from(entry.launchable);
            entries.push(entry);
        }
        entries.sort_unstable_by_key(|e| e.appid);
        let mut catalog = Self {
            entries,
            dlcs_by_parent,
            launchable_count,
            grid_dir,
            librarycache_dir: librarycache_dir.map(Path::to_owned),
            artwork_store,
        };
        catalog.refresh_patch_states(patches);
        Ok(catalog)
    }

    pub fn entries(&self) -> &[AppCatalogEntry] {
        &self.entries
    }

    pub fn dlc_info(&self, appid: u32) -> Option<AppDlcInfo> {
        let index = self
            .entries
            .binary_search_by_key(&appid, |e| e.appid)
            .ok()?;
        let entry = &self.entries[index];
        Some(AppDlcInfo {
            appid,
            name: entry.name.clone(),
            localized_name: entry.localized_name.clone(),
        })
    }

    pub fn dlcs_for_app(&self, parent_appid: u32) -> Vec<AppDlcInfo> {
        self.dlcs_by_parent
            .get(&parent_appid)
            .into_iter()
            .flatten()
            .map(|&appid| {
                self.dlc_info(appid).unwrap_or(AppDlcInfo {
                    appid,
                    name: None,
                    localized_name: None,
                })
            })
            .collect()
    }

    pub fn launchable_count(&self) -> usize {
        self.launchable_count
    }

    pub fn hidden_count(&self) -> usize {
        self.entries.len() - self.launchable_count
    }

    pub fn filter(&self, filter: &CatalogFilter) -> Vec<&AppCatalogEntry> {
        self.filter_indices(filter)
            .into_iter()
            .map(|i| &self.entries[i])
            .collect()
    }

    pub fn filter_indices(&self, filter: &CatalogFilter) -> Vec<usize> {
        let query = filter
            .query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_lowercase);
        let mut indices: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (!filter.launchable_only || e.launchable)
                    && (!filter.installed_only || e.installed)
                    && (!filter.modified_only || e.patch_state != PatchState::None)
                    && filter.app_type.as_ref().is_none_or(|t| {
                        e.app_type
                            .as_ref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(t))
                    })
                    && query.as_ref().is_none_or(|q| e.matches_query(q))
            })
            .map(|(i, _)| i)
            .collect();
        // Stable sorts retain AppID order within each group.
        match filter.sort_by {
            CatalogSort::AppIdAsc => {}
            CatalogSort::NameAsc => indices.sort_by_key(|&i| {
                let entry = &self.entries[i];
                (entry.display_name().is_none(), entry.sort_name.as_str())
            }),
            CatalogSort::ModifiedFirst => {
                indices.sort_by_key(|&i| self.entries[i].patch_state == PatchState::None)
            }
            CatalogSort::InstalledFirst => indices.sort_by_key(|&i| !self.entries[i].installed),
        }
        indices
    }

    pub fn set_artwork_context(
        &mut self,
        store: ManagedArtworkStore,
        grid_dir: Option<PathBuf>,
        patches: &PatchSet,
    ) {
        self.artwork_store = Some(store);
        self.set_grid_dir(grid_dir, patches);
    }

    pub fn set_grid_dir(&mut self, grid_dir: Option<PathBuf>, patches: &PatchSet) {
        self.grid_dir = grid_dir;
        self.refresh_patch_states(patches);
    }

    pub fn refresh_patch_states(&mut self, patches: &PatchSet) {
        // Merge the two ordered sequences once, including patches for absent apps.
        let mut pending = patches.apps.iter().peekable();
        for entry in &mut self.entries {
            while pending.next_if(|&(&id, _)| id < entry.appid).is_some() {}
            let patch = pending
                .next_if(|&(&id, _)| id == entry.appid)
                .map(|(_, p)| p);
            if patch.is_none() && entry.patch_state == PatchState::None {
                continue;
            }
            let icon = patch
                .filter(|p| p.enabled)
                .and_then(|p| p.artwork.get(&ArtworkSlot::Icon));
            let managed = match (icon, &self.artwork_store) {
                (Some(ArtworkPatch::Set { sha256, format, .. }), Some(store)) => {
                    store.existing_asset_path(sha256, *format).ok()
                }
                _ => None,
            };
            let target = managed
                .as_ref()
                .and(patch)
                .and_then(|patch| entry.icon_target(self.librarycache_dir.as_deref()?, patch));
            entry.update_patch_state(patch, |patch| {
                patch.artwork.iter().any(|(&slot, artwork)| {
                    if (slot.is_icon() && target.is_none())
                        || (slot.is_grid() && self.grid_dir.is_none())
                    {
                        return true;
                    }
                    !matches!(
                        slot_change(
                            self.grid_dir.as_deref(),
                            target.as_deref(),
                            patch.appid,
                            slot,
                            artwork,
                            managed.as_deref().filter(|_| slot.is_icon())
                        ),
                        Ok(None)
                    )
                })
            });
            entry.icon_path = managed.or_else(|| entry.official_icon_path.clone());
        }
    }

    // A single artwork edit already compared the live files while resolving the preview.
    pub fn refresh_artwork_state(&mut self, detail: &AppDetail) {
        if let Ok(index) = self
            .entries
            .binary_search_by_key(&detail.appid, |e| e.appid)
        {
            let entry = &mut self.entries[index];
            if detail
                .patch
                .as_ref()
                .is_some_and(|p| p.enabled && p.artwork.contains_key(&ArtworkSlot::Icon))
            {
                entry.icon_path.clone_from(&detail.artwork.icon);
            } else {
                entry.icon_path.clone_from(&entry.official_icon_path);
            }
            entry.update_patch_state(detail.patch.as_ref(), |patch| {
                (detail.active_account.is_none() && patch.has_grid_artwork())
                    || !detail.pending_artwork_changes.is_empty()
            });
        }
    }

    pub fn distinct_app_types(&self) -> Vec<String> {
        self.distinct_app_types_for(false)
    }

    pub fn distinct_app_types_for(&self, launchable_only: bool) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| !launchable_only || e.launchable)
            .filter_map(|e| e.app_type.as_deref())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}
