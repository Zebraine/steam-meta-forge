use std::{
    ffi::OsStr,
    io::{self, Write},
    path::Path,
};

use serde::Serialize;
use smf_core::{
    AppPlan, ApplyOptions, ArtworkPlannedChange, BackupArtworkRecord, BackupMonolithicRecord,
    VdfValue, apply_patches_store, list_backups, plan_apply_store, restore_backup_to_store,
};
use smf_vdf::shard_filename;

use crate::{
    CliError,
    cli::{ApplyArgs, BackupCommand},
    output::{Output, tree},
    paths::{Context, Paths},
};

fn change_value(w: &mut dyn Write, sign: char, value: Option<&VdfValue>) -> io::Result<()> {
    write!(w, "      {sign} ")?;
    match value {
        Some(VdfValue::Map(map)) => {
            writeln!(w, "Map")?;
            tree(w, map, 8)
        }
        Some(scalar) => writeln!(w, "{scalar:?}"),
        None => writeln!(w, "<absent>"),
    }
}

fn remaining(w: &mut dyn Write, skipped: &[u32], unchanged: &[u32]) -> io::Result<()> {
    writeln!(w, "Skipped missing apps: {skipped:?}")?;
    writeln!(w, "Unchanged apps: {unchanged:?}")
}

fn file_changes(w: &mut dyn Write, filename: &str, apps: &[AppPlan]) -> io::Result<()> {
    writeln!(w, "{filename}")?;
    for app in apps {
        writeln!(w, "  App {}", app.appid)?;
        for field in &app.changes {
            writeln!(w, "    /{}", field.path.join("/"))?;
            change_value(w, '-', field.before.as_ref())?;
            change_value(w, '+', field.after.as_ref())?;
        }
    }
    Ok(())
}

fn artwork_changes(
    w: &mut dyn Write,
    account: Option<&str>,
    changes: &[ArtworkPlannedChange],
) -> io::Result<()> {
    if let Some(id) = account {
        writeln!(w, "Steam account: {id}")?;
    }
    for change in changes {
        write!(w, "  App {} {}: ", change.appid, change.slot.as_str())?;
        if let Some(target) = &change.target_path {
            writeln!(w, "set {}", target.display())?;
        } else {
            writeln!(w, "clear")?;
        }
        for path in &change.remove_files {
            writeln!(w, "    remove {}", path.display())?;
        }
    }
    Ok(())
}

pub fn diff(ctx: &Context<'_>, out: Output<'_>) -> Result<(), CliError> {
    let patches = ctx.patches()?;
    let plan = if patches.has_enabled_artwork() {
        ctx.artwork_workspace()?.plan_apply(&patches)?
    } else {
        plan_apply_store(&ctx.store()?, &patches)?
    };
    out.show(&plan, |w| {
        if plan.is_empty() {
            writeln!(w, "No changes.")?;
        }
        for shard in plan.shards.values() {
            file_changes(w, &shard_filename(shard.shard), &shard.apps)?;
        }
        if !plan.monolithic_apps.is_empty() {
            file_changes(w, "appinfo.vdf", &plan.monolithic_apps)?;
        }
        artwork_changes(w, plan.artwork_account_id.as_deref(), &plan.artwork_changes)?;
        remaining(w, &plan.skipped_missing_apps, &plan.unchanged_apps)
    })
}

pub fn apply(ctx: &Context<'_>, args: ApplyArgs, out: Output<'_>) -> Result<(), CliError> {
    let patches = ctx.patches()?;
    let options = ApplyOptions {
        force_while_steam_running: args.force,
        create_backup: !args.no_backup,
        compact_strings: args.compact,
    };
    let (sharded, report) = if patches.has_enabled_artwork() {
        let workspace = ctx.artwork_workspace()?;
        (
            workspace.store.is_sharded(),
            workspace.apply_patches(&patches, &options)?,
        )
    } else {
        let backups = options
            .create_backup
            .then(|| ctx.paths.backups_dir())
            .transpose()?;
        let store = ctx.store()?;
        (
            store.is_sharded(),
            apply_patches_store(&store, &patches, backups.as_deref(), &options)?,
        )
    };
    if args.silent {
        return Ok(());
    }
    out.show(&report, |w| {
        writeln!(w, "Applied apps: {:?}", report.applied_apps)?;
        if sharded {
            writeln!(w, "Changed shards: {:?}", report.touched_shards)?;
        } else if report.touched_monolithic {
            writeln!(w, "Changed file: appinfo.vdf")?;
        } else {
            writeln!(w, "No changes to appinfo.vdf.")?;
        }
        artwork_changes(
            w,
            report.artwork_account_id.as_deref(),
            &report.artwork_changes,
        )?;
        writeln!(
            w,
            "Backup: {}",
            report.backup_id.as_deref().unwrap_or("none")
        )?;
        remaining(w, &report.skipped_missing_apps, &report.unchanged_apps)
    })
}

#[derive(Serialize)]
struct BackupSummary {
    id: String,
    created_at_unix: u64,
    shard_count: usize,
    file_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    monolithic: Option<BackupMonolithicRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    artwork: Option<BackupArtworkRecord>,
    affected_apps: Vec<u32>,
}

pub fn backup(paths: &Paths, command: BackupCommand, out: Output<'_>) -> Result<(), CliError> {
    // Backups are shared. Validate an explicit selection without requiring patches for recovery.
    if let Some(id) = &paths.profile {
        paths.profile_store()?.load_profile(id)?;
    }
    let root = paths.backups_dir()?;
    match command {
        BackupCommand::List => {
            let rows: Vec<_> = list_backups(&root)?
                .into_iter()
                .map(|backup| BackupSummary {
                    file_count: backup.file_count(),
                    id: backup.id,
                    created_at_unix: backup.created_at_unix,
                    shard_count: backup.shards.len(),
                    monolithic: backup.monolithic,
                    artwork: backup.artwork,
                    affected_apps: backup.affected_apps,
                })
                .collect();
            out.show(&rows, |w| {
                writeln!(
                    w,
                    "{:<18} | CREATED (UNIX) | FILES          | APPS",
                    "BACKUP ID"
                )?;
                for row in &rows {
                    let kind = if row.monolithic.is_some() {
                        "monolithic"
                    } else if row.shard_count == 1 {
                        "shard"
                    } else {
                        "shards"
                    };
                    let files = match &row.artwork {
                        Some(art) => {
                            let mut targets = vec![format!("{} artwork slots", art.slot_count())];
                            if let Some(id) = &art.account_id {
                                targets.push(format!("account {id}"));
                            }
                            if !art.icons.is_empty() {
                                targets.push("librarycache".into());
                            }
                            format!("{} ({})", row.file_count, targets.join(", "))
                        }
                        None => format!("{} ({kind})", row.file_count),
                    };
                    writeln!(
                        w,
                        "{:<18} | {:>14} | {:<14} | {:?}",
                        row.id, row.created_at_unix, files, row.affected_apps
                    )?;
                }
                Ok(())
            })
        }
        BackupCommand::Restore {
            backup_id, force, ..
        } => {
            let id = match backup_id {
                Some(id) => id,
                None => {
                    list_backups(&root)?
                        .into_iter()
                        .next()
                        .ok_or_else(|| {
                            CliError::Invalid(format!("no backups in {}", root.display()))
                        })?
                        .id
                }
            };
            // IDs from manifests and command-line arguments must be single directory names.
            if Path::new(&id).file_name() != Some(OsStr::new(&id)) {
                return Err(CliError::Invalid(format!("invalid backup ID: {id:?}")));
            }
            let store = paths.resolve()?.store()?;
            let report = restore_backup_to_store(&root.join(id), &store, force)?;
            out.show(&report, |w| {
                writeln!(w, "Restored backup: {}", report.backup_id)?;
                if report.restored_monolithic {
                    writeln!(w, "Restored file: appinfo.vdf")?;
                } else {
                    writeln!(w, "Restored shards: {:?}", report.restored_shards)?;
                }
                if report.restored_artwork_slots != 0 {
                    writeln!(
                        w,
                        "Restored artwork slots: {}",
                        report.restored_artwork_slots
                    )?;
                }
                writeln!(w, "Affected apps: {:?}", report.affected_apps)
            })
        }
    }
}
