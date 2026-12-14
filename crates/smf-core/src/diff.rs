use std::{collections::BTreeMap, io};

use serde::Serialize;
use smf_vdf::{V42Store, VdfError, VdfMap, VdfValue, shard_index_for_app};

use crate::{AppPatch, CoreError, PatchSet, patch::patched_vdf};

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
    pub shard: u8,
    pub changes: Vec<FieldChange>,
    pub updated_vdf: VdfMap,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ShardPlan {
    pub shard: u8,
    pub apps: Vec<AppPlan>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyPlan {
    pub shards: BTreeMap<u8, ShardPlan>,
    pub skipped_missing_apps: Vec<u32>,
    pub unchanged_apps: Vec<u32>,
}

impl ApplyPlan {
    pub fn is_empty(&self) -> bool {
        self.shards.is_empty()
    }

    pub fn total_changed_apps(&self) -> usize {
        self.shards.values().map(|shard| shard.apps.len()).sum()
    }

    pub fn total_changed_shards(&self) -> usize {
        self.shards.len()
    }
}

pub fn plan_apply(store: &V42Store, patches: &PatchSet) -> Result<ApplyPlan, CoreError> {
    patches.validate()?;
    let mut by_shard = BTreeMap::<u8, Vec<&AppPatch>>::new();
    for patch in patches.apps.values().filter(|patch| patch.enabled) {
        by_shard
            .entry(shard_index_for_app(patch.appid))
            .or_default()
            .push(patch);
    }

    let mut plan = ApplyPlan::default();
    for (shard, patches) in by_shard {
        let source = match store.load_shard(shard) {
            Ok(source) => source,
            Err(VdfError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                plan.skipped_missing_apps
                    .extend(patches.iter().map(|p| p.appid));
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        let mut apps = Vec::new();
        for patch in patches {
            let appid = patch.appid;
            let Some(before) = source.parse_app(appid)? else {
                plan.skipped_missing_apps.push(appid);
                continue;
            };
            let Some(updated_vdf) = patched_vdf(&before, patch)? else {
                plan.unchanged_apps.push(appid);
                continue;
            };
            apps.push(AppPlan {
                appid,
                shard,
                changes: diff_vdf(&before, &updated_vdf),
                updated_vdf,
            });
        }
        if !apps.is_empty() {
            plan.shards.insert(shard, ShardPlan { shard, apps });
        }
    }
    plan.skipped_missing_apps.sort_unstable();
    plan.unchanged_apps.sort_unstable();
    Ok(plan)
}
