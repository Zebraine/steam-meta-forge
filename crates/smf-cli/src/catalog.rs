use std::path::PathBuf;

use serde::Serialize;
use smf_core::{
    AppMetadataView, V42Store, VdfValue, detect_running_steam_pids, extract_metadata, list_backups,
};

use crate::{
    CliError,
    cli::ListArgs,
    output::{self, Output},
    paths::{Paths, load_patches},
};

#[derive(Serialize)]
struct DoctorReport {
    appinfo_dir: PathBuf,
    shard_count: usize,
    app_count: usize,
    steam_pids: Vec<u32>,
    patches_path: PathBuf,
    patches_exists: bool,
    patch_count: usize,
    backups_dir: PathBuf,
    backup_count: usize,
}

pub fn doctor(paths: &Paths, out: Output<'_>) -> Result<(), CliError> {
    let appinfo_dir = paths.appinfo_dir()?;
    let store = V42Store::open(&appinfo_dir)?;
    let patches_path = paths.patches_path()?;
    let backups_dir = paths.backups_dir()?;
    let report = DoctorReport {
        appinfo_dir,
        shard_count: store.list_shards_present().len(),
        app_count: store.list_app_ids()?.len(),
        steam_pids: detect_running_steam_pids(),
        patches_exists: patches_path.try_exists()?,
        patch_count: load_patches(&patches_path)?.apps.len(),
        patches_path,
        backup_count: list_backups(&backups_dir)?.len(),
        backups_dir,
    };
    out.show(&report, |w| {
        writeln!(w, "Appinfo: {}", report.appinfo_dir.display())?;
        writeln!(
            w,
            "v42 shards: {}    Apps: {}",
            report.shard_count, report.app_count
        )?;
        writeln!(w, "Steam PIDs: {:?}", report.steam_pids)?;
        let status = if report.patches_exists {
            "present"
        } else {
            "missing"
        };
        writeln!(
            w,
            "Patches: {} ({status}, {} apps)",
            report.patches_path.display(),
            report.patch_count
        )?;
        writeln!(
            w,
            "Backups: {} ({})",
            report.backups_dir.display(),
            report.backup_count
        )
    })
}

#[derive(Serialize)]
struct AppSummary {
    appid: u32,
    name: Option<String>,
    app_type: Option<String>,
    has_patch: bool,
}

pub fn list(paths: &Paths, filters: ListArgs, out: Output<'_>) -> Result<(), CliError> {
    let store = paths.store()?;
    let patches = paths.patches()?;
    let query = filters.query.map(|q| q.to_lowercase());
    let mut rows = Vec::new();

    // Load each shard once. Only name and type are needed for this view.
    for index in store.list_shards_present() {
        let shard = store.load_shard(index)?;
        for entry in shard.entries() {
            let appid = entry.appid;
            let has_patch = patches.apps.contains_key(&appid);
            if filters.modified_only && !has_patch {
                continue;
            }
            let Some(vdf) = shard.parse_app(appid)? else {
                continue;
            };
            let field = |key| {
                vdf.get_path(&["appinfo", "common", key])
                    .and_then(VdfValue::as_str)
            };
            let app_type = field("type");
            let name = field("name");
            if let Some(filter) = &filters.app_type
                && !app_type.is_some_and(|t| t.eq_ignore_ascii_case(filter))
            {
                continue;
            }
            if let Some(q) = &query
                && !appid.to_string().contains(q)
                && !name.is_some_and(|n| n.to_lowercase().contains(q))
            {
                continue;
            }
            rows.push(AppSummary {
                appid,
                has_patch,
                name: name.map(str::to_owned),
                app_type: app_type.map(str::to_owned),
            });
        }
    }
    rows.sort_unstable_by_key(|row| row.appid);
    if let Some(limit) = filters.limit {
        rows.truncate(limit);
    }

    out.show(&rows, |w| {
        writeln!(w, "{:>10} | {:<12} | PATCH | NAME", "APPID", "TYPE")?;
        for row in &rows {
            writeln!(
                w,
                "{:>10} | {:<12} | {:<5} | {}",
                row.appid,
                row.app_type.as_deref().unwrap_or("-"),
                if row.has_patch { "yes" } else { "-" },
                row.name.as_deref().unwrap_or("-")
            )?;
        }
        Ok(())
    })
}

#[derive(Serialize)]
struct Inspection {
    #[serde(flatten)]
    metadata: AppMetadataView,
    patch_enabled: Option<bool>,
}

pub fn inspect(
    paths: &Paths,
    appid: u32,
    with_patch: bool,
    raw: bool,
    out: Output<'_>,
) -> Result<(), CliError> {
    // Unpatched raw inspection works even if the patch file needs repair.
    let patches = (!raw || with_patch).then(|| paths.patches()).transpose()?;
    let patch = patches.as_ref().and_then(|set| set.apps.get(&appid));
    let vdf = paths.app(appid, patch.filter(|_| with_patch))?;
    if raw {
        return out.show(&vdf, |w| output::tree(w, &vdf, 0));
    }
    let view = Inspection {
        metadata: extract_metadata(appid, &vdf),
        patch_enabled: patch.map(|p| p.enabled),
    };
    out.show(&view, |w| {
        let status = match view.patch_enabled {
            Some(true) => "enabled",
            Some(false) => "disabled",
            None => "none",
        };
        let app = &view.metadata;
        writeln!(w, "AppID: {appid}    Patch: {status}")?;
        for (key, value) in [
            ("Name", &app.name),
            ("Sort as", &app.sort_as),
            ("Type", &app.app_type),
            ("Developer", &app.developer),
            ("Publisher", &app.publisher),
            ("OS", &app.oslist),
            ("Install directory", &app.installdir),
            ("Icon", &app.icon),
        ] {
            writeln!(w, "{key}: {}", value.as_deref().unwrap_or("-"))?;
        }
        for (key, date) in [
            ("Steam release date", app.steam_release_date),
            ("Original release date", app.original_release_date),
        ] {
            let value = date.map_or_else(|| "-".to_owned(), |d| d.to_string());
            writeln!(w, "{key}: {value}")?;
        }
        output::launch_entries(w, &app.launch_entries)
    })
}
