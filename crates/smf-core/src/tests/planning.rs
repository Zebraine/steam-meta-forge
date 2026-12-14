use std::fs;

use smf_vdf::{VdfMap, VdfValue};

use super::{NAME, cache, text};
use crate::{CoreError, FieldChange, PatchSet, PatchValue, diff_vdf, plan_apply};

#[test]
fn diff_reports_precise_additions_removals_type_changes_and_duplicate_occurrences() {
    let mut before = VdfMap::new();
    before.set_path(&["nested", "key"], text("1")).unwrap();
    before.set("removed", text("gone"));
    before.set("duplicate", text("same"));
    before.entries_mut().push(("duplicate".into(), text("old")));
    let mut after = before.clone();
    after
        .set_path(&["nested", "key"], VdfValue::Int32(1))
        .unwrap();
    after.remove("removed");
    after.entries_mut().last_mut().unwrap().1 = text("new");
    after.set("added", VdfValue::Uint64(42));
    assert!(diff_vdf(&before, &before).is_empty());
    assert_eq!(
        diff_vdf(&before, &after),
        [
            FieldChange {
                path: vec!["added".into()],
                before: None,
                after: Some(VdfValue::Uint64(42))
            },
            FieldChange {
                path: vec!["duplicate".into()],
                before: Some(text("old")),
                after: Some(text("new"))
            },
            FieldChange {
                path: vec!["nested".into(), "key".into()],
                before: Some(text("1")),
                after: Some(VdfValue::Int32(1))
            },
            FieldChange {
                path: vec!["removed".into()],
                before: Some(text("gone")),
                after: None
            },
        ]
    );
}

#[test]
fn pure_reordering_is_a_change_to_the_containing_map() {
    let mut before = VdfMap::new();
    before.set_path(&["launch", "0"], text("a")).unwrap();
    before.set_path(&["launch", "1"], text("b")).unwrap();
    let mut after = before.clone();
    after
        .get_mut("launch")
        .unwrap()
        .as_map_mut()
        .unwrap()
        .entries_mut()
        .reverse();
    assert_eq!(
        diff_vdf(&before, &after),
        [FieldChange {
            path: vec!["launch".into()],
            before: before.get("launch").cloned(),
            after: after.get("launch").cloned(),
        }]
    );
}

#[test]
fn plan_reads_only_enabled_shards_and_classifies_missing_and_unchanged_apps() {
    let (_temp, store) = cache();
    let original = fs::read(store.shard_path(0)).unwrap();
    fs::write(store.shard_path(3), b"unrelated broken shard").unwrap();
    fs::write(store.shard_path(5), b"not targeted").unwrap();
    let mut patches = PatchSet::default();
    for appid in [286, 375, 11, 142] {
        patches.set_field(appid, NAME, PatchValue::String("renamed".into()));
    }
    patches.set_app_enabled(142, false);
    patches.set_field(299, NAME, PatchValue::String("Game 299".into()));
    patches.remove_field(87, ["absent"]);
    let plan = plan_apply(&store, &patches).unwrap();
    assert!(!plan.is_empty());
    assert_eq!(plan.total_changed_apps(), 1);
    assert_eq!(plan.total_changed_shards(), 1);
    assert_eq!(plan.total_changed_files(), 1);
    assert_eq!(plan.version, crate::AppInfoVersion::V42);
    assert_eq!(plan.skipped_missing_apps, [11, 375]);
    assert_eq!(plan.unchanged_apps, [87, 299]);
    let app = &plan.shards[&0].apps[0];
    assert_eq!(app.appid, 286);
    assert_eq!(app.shard, Some(0));
    assert_eq!(app.changes.len(), 1);
    assert_eq!(app.changes[0].path, NAME);
    assert_eq!(app.changes[0].before, Some(text("Game 286")));
    assert_eq!(app.changes[0].after, Some(text("renamed")));
    assert_eq!(app.updated_vdf.get_path(NAME), Some(&text("renamed")));
    assert_eq!(fs::read(store.shard_path(0)).unwrap(), original);
    patches.set_app_enabled(142, true);
    assert!(matches!(
        plan_apply(&store, &patches),
        Err(CoreError::Vdf(_))
    ));
}
