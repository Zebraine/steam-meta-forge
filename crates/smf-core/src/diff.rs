use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

use serde::Serialize;
use smf_vdf::{
    AppInfoStore, AppInfoVersion, MonolithicAppInfo, V42Store, VdfError, VdfMap, VdfValue,
    shard_index_for_app,
};

use crate::{
    AppPatch, ArtworkPlannedChange, ArtworkSlot, CoreError, ManagedArtworkStore, PatchSet,
    SteamAccount, patch::patched_vdf, plan_artwork_apply,
};

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct FieldChange {
    pub path: Vec<String>,
    pub before: Option<VdfValue>,
    pub after: Option<VdfValue>,
}

pub fn diff_vdf(before: &VdfMap, after: &VdfMap) -> Vec<FieldChange> {
    let mut changes = Vec::new();
    diff_map(before, after, &mut Vec::new(), &mut changes);
    changes
}

fn diff_map(
    before: &VdfMap,
    after: &VdfMap,
    path: &mut Vec<String>,
    changes: &mut Vec<FieldChange>,
) {
    if before == after {
        return;
    }
    // Pair duplicate keys by occurrence, in the same order as VdfMap lookups.
    let mut fields = BTreeMap::<&str, (Vec<_>, Vec<_>)>::new();
    for (key, value) in before.entries() {
        fields.entry(key).or_default().0.push(value);
    }
    for (key, value) in after.entries() {
        fields.entry(key).or_default().1.push(value);
    }
    let start = changes.len();
    for (key, (left, right)) in fields {
        path.push(key.to_owned());
        for i in 0..left.len().max(right.len()) {
            let pair = (left.get(i).copied(), right.get(i).copied());
            match pair {
                (Some(VdfValue::Map(a)), Some(VdfValue::Map(b))) => diff_map(a, b, path, changes),
                (a, b) if a != b => changes.push(FieldChange {
                    path: path.clone(),
                    before: a.cloned(),
                    after: b.cloned(),
                }),
                _ => {}
            }
        }
        path.pop();
    }
    // A pure reordering (e.g. a launch menu) has no changed leaf to point at.
    if start == changes.len() {
        changes.push(FieldChange {
            path: path.clone(),
            before: Some(VdfValue::Map(before.clone())),
            after: Some(VdfValue::Map(after.clone())),
        });
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct AppPlan {
    pub appid: u32,
    pub shard: Option<u8>,
    pub changes: Vec<FieldChange>,
    pub updated_vdf: VdfMap,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ShardPlan {
    pub shard: u8,
    pub apps: Vec<AppPlan>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ApplyPlan {
    pub version: AppInfoVersion,
    pub shards: BTreeMap<u8, ShardPlan>,
    pub monolithic_apps: Vec<AppPlan>,
    pub artwork_changes: Vec<ArtworkPlannedChange>,
    pub artwork_account_id: Option<String>,
    pub skipped_missing_apps: Vec<u32>,
    pub unchanged_apps: Vec<u32>,
}

impl Default for ApplyPlan {
    fn default() -> Self {
        Self {
            version: AppInfoVersion::V42,
            shards: BTreeMap::new(),
            monolithic_apps: Vec::new(),
            artwork_changes: Vec::new(),
            artwork_account_id: None,
            skipped_missing_apps: Vec::new(),
            unchanged_apps: Vec::new(),
        }
    }
}

impl ApplyPlan {
    pub fn is_empty(&self) -> bool {
        self.shards.is_empty() && self.monolithic_apps.is_empty() && self.artwork_changes.is_empty()
    }

    pub fn total_changed_apps(&self) -> usize {
        self.changed_apps().len()
    }

    pub(crate) fn changed_apps(&self) -> BTreeSet<u32> {
        self.shards
            .values()
            .flat_map(|s| &s.apps)
            .chain(&self.monolithic_apps)
            .map(|a| a.appid)
            .chain(self.artwork_changes.iter().map(|c| c.appid))
            .collect()
    }

    pub fn total_changed_shards(&self) -> usize {
        self.shards.len()
    }

    pub fn total_changed_files(&self) -> usize {
        self.shards.len()
            + usize::from(!self.monolithic_apps.is_empty())
            + self
                .artwork_changes
                .iter()
                .map(|c| usize::from(c.target_path.is_some()) + c.remove_files.len())
                .sum::<usize>()
    }
}

// The VDF pass already has each effective app in memory. Keep only the hashes
// needed by icon overrides so a large appinfo.vdf is parsed just once.
#[derive(Default)]
pub(crate) struct MetadataPlan {
    pub plan: ApplyPlan,
    icon_hashes: BTreeMap<u32, String>,
}

pub(crate) struct ArtworkContext<'a> {
    pub account: Option<SteamAccount>,
    pub librarycache_dir: &'a Path,
    pub assets: ManagedArtworkStore,
}

impl MetadataPlan {
    fn new(version: AppInfoVersion) -> Self {
        Self {
            plan: ApplyPlan {
                version,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(crate) fn finish(
        self,
        patches: &PatchSet,
        artwork: Option<&ArtworkContext<'_>>,
    ) -> Result<ApplyPlan, CoreError> {
        let mut plan = self.plan;
        let Some(artwork) = artwork else {
            patches.require_vdf_only()?;
            return Ok(plan);
        };
        let account = artwork.account.as_ref();
        plan.artwork_changes = plan_artwork_apply(
            account.map(|a| a.grid_dir.as_path()),
            artwork.librarycache_dir,
            &self.icon_hashes,
            patches,
            &artwork.assets,
        )?;
        plan.artwork_account_id = account.map(|a| a.account_id.clone());
        let changed = plan.changed_apps();
        plan.unchanged_apps.retain(|id| !changed.contains(id));
        plan.unchanged_apps.extend(
            patches
                .apps
                .values()
                .filter(|p| p.enabled && p.is_grid_only() && !changed.contains(&p.appid))
                .map(|p| p.appid),
        );
        plan.unchanged_apps.sort_unstable();
        Ok(plan)
    }

    fn plan_app(
        &mut self,
        patch: &AppPatch,
        shard: Option<u8>,
        before: Option<VdfMap>,
    ) -> Result<(), CoreError> {
        let appid = patch.appid;
        let Some(before) = before else {
            self.plan.skipped_missing_apps.push(appid);
            return Ok(());
        };
        let updated = patched_vdf(&before, patch)?;
        if patch.artwork.contains_key(&ArtworkSlot::Icon)
            && let Some(hash) = updated
                .as_ref()
                .unwrap_or(&before)
                .get_path(&["appinfo", "common", "icon"])
                .and_then(VdfValue::as_str)
        {
            self.icon_hashes.insert(appid, hash.to_owned());
        }
        let Some(updated_vdf) = updated else {
            self.plan.unchanged_apps.push(appid);
            return Ok(());
        };
        let app = AppPlan {
            appid,
            shard,
            changes: diff_vdf(&before, &updated_vdf),
            updated_vdf,
        };
        match shard {
            Some(shard) => self
                .plan
                .shards
                .entry(shard)
                .or_insert_with(|| ShardPlan {
                    shard,
                    apps: Vec::new(),
                })
                .apps
                .push(app),
            None => self.plan.monolithic_apps.push(app),
        }
        Ok(())
    }
}

pub fn plan_apply_store(store: &AppInfoStore, patches: &PatchSet) -> Result<ApplyPlan, CoreError> {
    patches.require_vdf_only()?;
    Ok(plan_metadata(store, patches)?.plan)
}

pub(crate) fn plan_metadata(
    store: &AppInfoStore,
    patches: &PatchSet,
) -> Result<MetadataPlan, CoreError> {
    match store {
        AppInfoStore::V42(store) => plan_shards(store, patches),
        AppInfoStore::Monolithic(store) if patches.metadata_patches().next().is_none() => {
            patches.validate()?;
            Ok(MetadataPlan::new(store.version()))
        }
        AppInfoStore::Monolithic(store) => plan_monolithic(&store.load()?, patches),
    }
}

pub(crate) fn plan_monolithic(
    source: &MonolithicAppInfo,
    patches: &PatchSet,
) -> Result<MetadataPlan, CoreError> {
    patches.validate()?;
    let mut plan = MetadataPlan::new(source.version());
    for patch in patches.metadata_patches() {
        plan.plan_app(patch, None, source.parse_app(patch.appid)?)?;
    }
    Ok(plan)
}

pub fn plan_apply(store: &V42Store, patches: &PatchSet) -> Result<ApplyPlan, CoreError> {
    patches.require_vdf_only()?;
    Ok(plan_shards(store, patches)?.plan)
}

pub(crate) fn plan_shards(store: &V42Store, patches: &PatchSet) -> Result<MetadataPlan, CoreError> {
    patches.validate()?;
    let mut by_shard = BTreeMap::<u8, Vec<&AppPatch>>::new();
    for patch in patches.metadata_patches() {
        by_shard
            .entry(shard_index_for_app(patch.appid))
            .or_default()
            .push(patch);
    }

    let mut metadata = MetadataPlan::default();
    for (shard, patches) in by_shard {
        let source = match store.load_shard(shard) {
            Ok(source) => source,
            Err(VdfError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                metadata
                    .plan
                    .skipped_missing_apps
                    .extend(patches.iter().map(|p| p.appid));
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        for patch in patches {
            metadata.plan_app(patch, Some(shard), source.parse_app(patch.appid)?)?;
        }
    }
    metadata.plan.skipped_missing_apps.sort_unstable();
    metadata.plan.unchanged_apps.sort_unstable();
    Ok(metadata)
}
