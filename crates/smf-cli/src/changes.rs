use std::{
    ffi::OsStr,
    io::{self, Write},
    path::Path,
};

use serde::Serialize;
use smf_core::{ApplyOptions, VdfValue, apply_patches, list_backups, plan_apply, restore_backup};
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

pub fn diff(ctx: &Context<'_>, out: Output<'_>) -> Result<(), CliError> {
    let patches = ctx.patches()?;
    let plan = plan_apply(&ctx.store()?, &patches)?;
    out.show(&plan, |w| {
        if plan.is_empty() {
            writeln!(w, "No changes.")?;
        }
        for shard in plan.shards.values() {
            writeln!(w, "{}", shard_filename(shard.shard))?;
            for app in &shard.apps {
                writeln!(w, "  App {}", app.appid)?;
                for field in &app.changes {
                    writeln!(w, "    /{}", field.path.join("/"))?;
                    change_value(w, '-', field.before.as_ref())?;
                    change_value(w, '+', field.after.as_ref())?;
                }
            }
        }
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
    let backups = options
        .create_backup
        .then(|| ctx.paths.backups_dir())
        .transpose()?;
    let report = apply_patches(&ctx.store()?, &patches, backups.as_deref(), &options)?;
    if args.silent {
        return Ok(());
    }
    out.show(&report, |w| {
        writeln!(w, "Applied apps: {:?}", report.applied_apps)?;
        writeln!(w, "Changed shards: {:?}", report.touched_shards)?;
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
                    id: backup.id,
                    created_at_unix: backup.created_at_unix,
                    shard_count: backup.shards.len(),
                    affected_apps: backup.affected_apps,
                })
                .collect();
            out.show(&rows, |w| {
                writeln!(w, "{:<18} | CREATED (UNIX) | SHARDS | APPS", "BACKUP ID")?;
                for row in &rows {
                    writeln!(
                        w,
                        "{:<18} | {:>14} | {:>6} | {:?}",
                        row.id, row.created_at_unix, row.shard_count, row.affected_apps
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
            let installation = paths.resolve()?.installation()?;
            let report = restore_backup(&root.join(id), &installation.appinfo_dir, force)?;
            out.show(&report, |w| {
                writeln!(w, "Restored backup: {}", report.backup_id)?;
                writeln!(w, "Restored shards: {:?}", report.restored_shards)?;
                writeln!(w, "Affected apps: {:?}", report.affected_apps)
            })
        }
    }
}
