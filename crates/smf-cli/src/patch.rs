use std::collections::HashSet;

use serde::Serialize;
use smf_core::{AppPatch, LaunchEntry, PatchSet, PatchValue, extract_launch_entries};

use crate::{
    CliError,
    cli::{FieldPath, LaunchArgs, MetaFields, PatchCommand, ValueType},
    output::{self, Output},
    paths::{Context, load_app},
};

pub fn run(ctx: &Context<'_>, command: PatchCommand, out: Output<'_>) -> Result<(), CliError> {
    let mut patches = ctx.patches()?;
    let appid = match command {
        PatchCommand::List => return list(&patches, out),
        PatchCommand::SetMeta { appid, fields } => {
            set_meta(&mut patches, appid, *fields);
            appid
        }
        PatchCommand::Set {
            appid,
            path,
            value,
            value_type,
        } => {
            patches.set_field(appid, path.segments()?, value_type.parse(value)?);
            appid
        }
        PatchCommand::Unset { appid, path } => {
            patches.remove_field(appid, path.segments()?);
            appid
        }
        PatchCommand::LaunchList { appid } => {
            let entries = menu(ctx, &patches, appid)?;
            return out.show(&entries, |w| output::launch_entries(w, &entries));
        }
        PatchCommand::LaunchAdd(args) => {
            let appid = args.appid;
            let mut entries = menu(ctx, &patches, appid)?;
            upsert_entry(&mut entries, args);
            patches.set_launch_entries(appid, entries);
            appid
        }
        PatchCommand::LaunchRemove { appid, entry_id } => {
            let mut entries = menu(ctx, &patches, appid)?;
            let index = entries
                .iter()
                .position(|e| e.id == entry_id)
                .ok_or_else(|| {
                    CliError::Invalid(format!(
                        "launch entry {entry_id:?} not found for app {appid}"
                    ))
                })?;
            entries.remove(index);
            patches.set_launch_entries(appid, entries);
            appid
        }
        PatchCommand::Enable { appid } | PatchCommand::Disable { appid } => {
            let patch = patches
                .apps
                .get_mut(&appid)
                .ok_or(CliError::MissingPatch(appid))?;
            patch.enabled = matches!(command, PatchCommand::Enable { .. });
            appid
        }
        PatchCommand::Drop { appid } => {
            patches
                .remove_app(appid)
                .ok_or(CliError::MissingPatch(appid))?;
            appid
        }
    };
    ctx.save_patches(&patches)?;
    let result = PatchResult {
        appid,
        patch: patches.apps.get(&appid),
    };
    out.show(&result, |w| match result.patch {
        Some(patch) => writeln!(
            w,
            "Saved patch for app {appid} ({} operations).",
            patch.ops.len()
        ),
        None => writeln!(w, "Dropped patch for app {appid}."),
    })
}

#[derive(Serialize)]
struct PatchResult<'a> {
    appid: u32,
    patch: Option<&'a AppPatch>,
}

#[derive(Serialize)]
struct PatchSummary<'a> {
    appid: u32,
    enabled: bool,
    ops: usize,
    note: Option<&'a str>,
}

fn list(patches: &PatchSet, out: Output<'_>) -> Result<(), CliError> {
    let rows: Vec<_> = patches
        .apps
        .values()
        .map(|patch| PatchSummary {
            appid: patch.appid,
            enabled: patch.enabled,
            ops: patch.ops.len(),
            note: patch.note.as_deref(),
        })
        .collect();
    out.show(&rows, |w| {
        writeln!(w, "{:>10} | ENABLED | OPS | NOTE", "APPID")?;
        for row in &rows {
            writeln!(
                w,
                "{:>10} | {:<7} | {:>3} | {}",
                row.appid,
                row.enabled,
                row.ops,
                row.note.unwrap_or("")
            )?;
        }
        Ok(())
    })
}

impl FieldPath {
    fn segments(self) -> Result<Vec<String>, CliError> {
        if self.path.len() > smf_vdf::binary::MAX_DEPTH + 1 {
            return Err(smf_vdf::VdfError::DepthLimitExceeded.into());
        }
        Ok(self.path)
    }
}

impl ValueType {
    fn parse(self, value: String) -> Result<PatchValue, CliError> {
        let invalid = || CliError::Invalid(format!("invalid {self:?} value: {value:?}"));
        Ok(match self {
            Self::String => PatchValue::String(value),
            Self::Int32 => PatchValue::Int32(value.parse().map_err(|_| invalid())?),
            Self::Float32 => {
                let number: f32 = value.parse().map_err(|_| invalid())?;
                if !number.is_finite() {
                    return Err(invalid());
                }
                PatchValue::Float32(number)
            }
            Self::Uint64 => PatchValue::Uint64(value.parse().map_err(|_| invalid())?),
            Self::Pointer => PatchValue::Pointer(value.parse().map_err(|_| invalid())?),
        })
    }
}

fn set_meta(patches: &mut PatchSet, appid: u32, fields: MetaFields) {
    for (section, key, value) in [
        ("common", "name", fields.name),
        ("common", "sort_as", fields.sort_as),
        ("common", "type", fields.app_type),
        ("common", "oslist", fields.oslist),
        ("config", "installdir", fields.installdir),
    ] {
        if let Some(value) = value {
            patches.set_field(appid, ["appinfo", section, key], PatchValue::String(value));
        }
    }
    for (role, value) in [
        ("developer", fields.developer),
        ("publisher", fields.publisher),
    ] {
        if let Some(name) = value {
            patches.set_company(appid, role, name);
        }
    }
    for (lang, name) in fields.localized_name {
        patches.set_field(
            appid,
            ["appinfo", "common", "name_localized", &lang],
            PatchValue::String(name),
        );
    }
    for lang in fields.unset_localized_name {
        patches.remove_field(appid, ["appinfo", "common", "name_localized", &lang]);
    }
    for lang in fields.revert_localized_name {
        patches.revert_field(appid, &["appinfo", "common", "name_localized", &lang]);
    }
    for (key, date) in [
        ("steam_release_date", fields.release_date),
        ("original_release_date", fields.original_release_date),
    ] {
        if let Some(date) = date {
            patches.set_field(appid, ["appinfo", "common", key], PatchValue::Int32(date));
        }
    }
    if let Some(note) = fields.note {
        let patch = patches.apps.entry(appid).or_insert_with(|| AppPatch {
            appid,
            enabled: true,
            note: None,
            ops: Vec::new(),
        });
        patch.note = Some(note);
    }
}

fn menu(ctx: &Context<'_>, patches: &PatchSet, appid: u32) -> Result<Vec<LaunchEntry>, CliError> {
    let vdf = load_app(&ctx.store()?, appid, patches.apps.get(&appid))?;
    Ok(extract_launch_entries(&vdf))
}

fn next_id(entries: &[LaunchEntry]) -> String {
    let used: HashSet<_> = entries.iter().map(|e| e.id.as_str()).collect();
    let mut id = 0usize;
    while used.contains(id.to_string().as_str()) {
        id += 1;
    }
    id.to_string()
}

fn upsert_entry(entries: &mut Vec<LaunchEntry>, args: LaunchArgs) {
    let id = args.id.unwrap_or_else(|| next_id(entries));
    let index = entries.iter().position(|e| e.id == id).unwrap_or_else(|| {
        entries.push(LaunchEntry {
            id,
            ..LaunchEntry::default()
        });
        entries.len() - 1
    });
    // Preserve unknown VDF fields, menu order and filters omitted on update.
    let entry = &mut entries[index];
    entry.executable = args.executable;
    for (target, value) in [
        (&mut entry.arguments, args.args),
        (&mut entry.workingdir, args.workingdir),
        (&mut entry.description, args.description),
        (&mut entry.launch_type, args.launch_type),
        (&mut entry.oslist, args.oslist),
        (&mut entry.osarch, args.osarch),
        (&mut entry.betakey, args.betakey),
        (&mut entry.ownsdlc, args.ownsdlc),
    ] {
        if value.is_some() {
            *target = value;
        }
    }
}
