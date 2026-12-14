use std::{
    io::{self, Write},
    path::Path,
};

use serde::Serialize;
use serde_json::json;
use smf_core::{
    AppInfoStore, AppPatch, ArtworkPatch, ArtworkPreview, ArtworkSlot, ProfileStore,
    SteamInstallation, VdfMap, resolve_app_artwork, resolve_steam_account,
};

use crate::{
    CliError,
    cli::{ArtworkCommand, ConfigCommand},
    output::Output,
    paths::{Context, PatchSource, load_app},
};

pub fn config(
    store: &ProfileStore,
    command: ConfigCommand,
    out: Output<'_>,
) -> Result<(), CliError> {
    let ConfigCommand::Set { steam_account, .. } = command;
    store.ensure_initialized()?;
    let state = store.update_state(|state| {
        state.steam_account_id = steam_account;
        Ok(())
    })?;
    out.show(&json!({"steam_account_id": state.steam_account_id}), |w| {
        writeln!(
            w,
            "Steam account: {}",
            state.steam_account_id.as_deref().unwrap_or("automatic")
        )
    })
}

pub fn run(ctx: &Context<'_>, command: ArtworkCommand, out: Output<'_>) -> Result<(), CliError> {
    if let ArtworkCommand::List { appid } = command {
        let patches = ctx.patches()?;
        let patch = patches.apps.get(&appid);
        let installation = ctx.installation()?;
        let store = AppInfoStore::open(&installation.appinfo_path)?;
        let vdf = load_app(&store, appid, patch)?;
        let preview = preview(ctx, &installation, appid, &vdf, patch)?;
        let rows = slots(&preview, patch);
        return out.show(&rows, |w| print_slots(w, &rows));
    }
    let PatchSource::Profile { store, id, .. } = &ctx.source else {
        return Err(CliError::Invalid(
            "managed artwork requires a profile and cannot use standalone --patches".into(),
        ));
    };
    let (appid, slot, patch) = match command {
        ArtworkCommand::Set {
            appid,
            slot,
            image_path,
        } => {
            let patch = store.set_artwork_from_file(id, appid, slot, &image_path)?;
            (appid, slot, Some(patch))
        }
        ArtworkCommand::Clear { appid, slot } => {
            store.clear_artwork(id, appid, slot)?;
            (appid, slot, Some(ArtworkPatch::Clear))
        }
        ArtworkCommand::Revert { appid, slot } => {
            store.revert_artwork(id, appid, slot)?;
            (appid, slot, None)
        }
        ArtworkCommand::List { .. } => unreachable!(),
    };
    out.show(
        &json!({"appid":appid, "slot":slot, "profile":id, "patch":patch}),
        |w| {
            writeln!(
                w,
                "App {appid} {} in profile {id}: {}",
                slot.as_str(),
                describe(patch.as_ref())
            )
        },
    )
}

pub fn preview(
    ctx: &Context<'_>,
    installation: &SteamInstallation,
    appid: u32,
    vdf: &VdfMap,
    patch: Option<&AppPatch>,
) -> Result<ArtworkPreview, CliError> {
    let official =
        resolve_app_artwork(&installation.librarycache_dir, appid, vdf, &ctx.languages());
    let account = resolve_steam_account(&installation.root, ctx.preferred_account_id())?;
    let assets = match &ctx.source {
        PatchSource::Profile { store, .. } => Some(store.artwork_store()),
        PatchSource::File(_) => None,
    };
    Ok(ArtworkPreview::resolve(
        appid,
        official,
        &installation.librarycache_dir,
        vdf.get_path(&["appinfo", "common", "icon"])
            .and_then(|v| v.as_str()),
        account,
        patch,
        assets.as_ref(),
    )?)
}

#[derive(Serialize)]
pub struct Slot<'a> {
    slot: ArtworkSlot,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_hash: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_path: Option<&'a Path>,
    official_artwork: Option<&'a Path>,
    custom_grid: Option<&'a Path>,
    profile_override: Option<&'a ArtworkPatch>,
    effective_artwork: Option<&'a Path>,
    pending: bool,
}

pub fn slots<'a>(preview: &'a ArtworkPreview, patch: Option<&'a AppPatch>) -> [Slot<'a>; 5] {
    ArtworkSlot::ALL.map(|slot| Slot {
        slot,
        icon_hash: preview.icon_hash.as_deref().filter(|_| slot.is_icon()),
        target_path: preview.icon_target.as_deref().filter(|_| slot.is_icon()),
        official_artwork: preview.official_artwork.get(slot),
        custom_grid: preview.custom_grid.get(slot),
        profile_override: patch.and_then(|p| p.artwork.get(&slot)),
        effective_artwork: preview.artwork.get(slot),
        pending: preview
            .pending_artwork_changes
            .iter()
            .any(|change| change.slot == slot),
    })
}

fn describe(patch: Option<&ArtworkPatch>) -> String {
    match patch {
        Some(ArtworkPatch::Set {
            sha256,
            format,
            width,
            height,
        }) => format!("set {sha256}.{} ({width}x{height})", format.ext()),
        Some(ArtworkPatch::Clear) => "clear".into(),
        None => "no override".into(),
    }
}

pub fn print_slots(w: &mut dyn Write, rows: &[Slot<'_>]) -> io::Result<()> {
    for row in rows {
        writeln!(
            w,
            "  {}: {}{}",
            row.slot.as_str(),
            describe(row.profile_override),
            if row.pending { " (pending)" } else { "" }
        )?;
        if let Some(hash) = row.icon_hash {
            writeln!(w, "    Icon hash: {hash}")?;
        }
        if let Some(target) = row.target_path {
            writeln!(w, "    Target: {}", target.display())?;
        }
        let mut print_path = |name: &str, path: Option<&Path>| {
            writeln!(
                w,
                "    {name}: {}",
                path.map(|p| p.to_string_lossy()).unwrap_or("-".into())
            )
        };
        print_path("Official", row.official_artwork)?;
        if row.slot.is_grid() {
            print_path("Custom grid", row.custom_grid)?;
        }
        print_path("Effective", row.effective_artwork)?;
    }
    Ok(())
}
