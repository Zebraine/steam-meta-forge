use std::path::{Path, PathBuf};

use serde::Serialize;
use smf_core::{
    AppArtwork, AppCatalog, AppInfoStore, AppInfoVersion, AppMetadataView, ArtworkPatch,
    ArtworkPreview, ArtworkSlot, CatalogFilter, CatalogSort, CoreError, PatchState, SteamAccount,
    SteamInstallKind, SteamInstallation, SteamLibraryIndex, detect_running_steam_pids,
    discover_steam_accounts, extract_metadata, list_backups, resolve_steam_account,
};

use crate::{
    CliError, artwork,
    cli::{ListArgs, ListSort},
    output::{self, Output},
    paths::{Context, PatchSource, load_app},
};

fn load_library(installation: &SteamInstallation) -> Result<SteamLibraryIndex, CliError> {
    SteamLibraryIndex::load_optional_from_steam_root(&installation.root).map_err(|source| {
        CliError::AtPath {
            path: installation.libraryfolders_vdf.clone(),
            source,
        }
    })
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum PatchMode<'a> {
    Profile {
        config_dir: &'a Path,
        active_profile: &'a str,
        selected_profile: &'a str,
        profile_count: usize,
    },
    Standalone,
}

#[derive(Serialize)]
struct DoctorReport<'a> {
    steam_root: PathBuf,
    kind: SteamInstallKind,
    appinfo_dir: PathBuf,
    appinfo_path: PathBuf,
    appinfo_version: AppInfoVersion,
    shard_count: usize,
    app_count: usize,
    library_count: usize,
    installed_app_count: usize,
    steam_pids: Vec<u32>,
    steam_accounts: Vec<SteamAccount>,
    steam_account_id: Option<String>,
    #[serde(flatten)]
    mode: PatchMode<'a>,
    patches_path: PathBuf,
    patches_exists: bool,
    patch_count: usize,
    backups_dir: PathBuf,
    backup_count: usize,
}

pub fn doctor(ctx: &Context<'_>, out: Output<'_>) -> Result<(), CliError> {
    let (mode, patches_path, patch_count) = match &ctx.source {
        PatchSource::File(path) => (
            PatchMode::Standalone,
            path.to_path_buf(),
            ctx.patches()?.apps.len(),
        ),
        PatchSource::Profile { store, id, state } => {
            let profiles = store.list_profiles()?;
            let mode = PatchMode::Profile {
                config_dir: store.config_root(),
                active_profile: &state.active_profile,
                selected_profile: id,
                profile_count: profiles.len(),
            };
            let selected = profiles
                .into_iter()
                .find(|p| p.id == *id)
                .ok_or_else(|| CoreError::ProfileNotFound(id.clone()))?;
            (mode, selected.path, selected.app_count)
        }
    };
    let installation = ctx.installation()?;
    let store = AppInfoStore::open(&installation.appinfo_path)?;
    let library = load_library(&installation)?;
    let backups_dir = ctx.paths.backups_dir()?;
    let steam_accounts = discover_steam_accounts(&installation.root)?;
    let steam_account_id = ctx
        .preferred_account_id()
        .map(str::to_owned)
        .or_else(|| steam_accounts.first().map(|a| a.account_id.clone()));
    let report = DoctorReport {
        steam_accounts,
        steam_account_id,
        steam_root: installation.root,
        kind: installation.kind,
        appinfo_dir: installation.appinfo_dir,
        appinfo_path: installation.appinfo_path,
        appinfo_version: store.version(),
        shard_count: store.v42().map_or(0, |v42| v42.list_shards_present().len()),
        app_count: store.list_app_ids()?.len(),
        library_count: library.folders.len(),
        installed_app_count: library.installed_app_ids().len(),
        steam_pids: detect_running_steam_pids(),
        mode,
        patches_exists: patches_path.try_exists()?,
        patches_path,
        patch_count,
        backup_count: list_backups(&backups_dir)?.len(),
        backups_dir,
    };
    out.show(&report, |w| {
        writeln!(w, "Steam root: {}", report.steam_root.display())?;
        writeln!(w, "Kind: {:?}", report.kind)?;
        writeln!(w, "Appinfo: {}", report.appinfo_path.display())?;
        if store.is_sharded() {
            writeln!(w, "Format: v42 (sharded)")?;
            writeln!(
                w,
                "v42 shards: {}    Apps: {}",
                report.shard_count, report.app_count
            )?;
        } else {
            let version = if report.appinfo_version == AppInfoVersion::V41 {
                "v41"
            } else {
                "v40"
            };
            writeln!(w, "Format: {version} (monolithic)")?;
            writeln!(w, "Apps: {}", report.app_count)?;
        }
        writeln!(
            w,
            "Libraries: {}    Installed apps: {}",
            report.library_count, report.installed_app_count
        )?;
        writeln!(w, "Steam PIDs: {:?}", report.steam_pids)?;
        writeln!(
            w,
            "Selected Steam account: {}",
            report.steam_account_id.as_deref().unwrap_or("none")
        )?;
        for account in &report.steam_accounts {
            writeln!(
                w,
                "  {}  {}  {}  {}",
                account.account_id,
                account.account_name.as_deref().unwrap_or("-"),
                account.persona_name.as_deref().unwrap_or("-"),
                account.grid_dir.display()
            )?;
        }
        match report.mode {
            PatchMode::Standalone => writeln!(w, "Mode: standalone patch file")?,
            PatchMode::Profile {
                config_dir,
                active_profile,
                selected_profile,
                profile_count,
            } => {
                writeln!(
                    w,
                    "Mode: profile    Config directory: {}",
                    config_dir.display()
                )?;
                writeln!(
                    w,
                    "Profiles: {profile_count}    Active profile: {active_profile}"
                )?;
                writeln!(w, "Selected profile: {selected_profile}")?;
            }
        }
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
struct AppSummary<'a> {
    appid: u32,
    name: Option<&'a str>,
    localized_name: Option<&'a str>,
    app_type: Option<&'a str>,
    launchable: bool,
    installed: bool,
    size_on_disk: Option<u64>,
    icon_path: Option<&'a Path>,
    has_patch: bool,
    patch_state: &'static str,
}

pub fn list(ctx: &Context<'_>, args: ListArgs, out: Output<'_>) -> Result<(), CliError> {
    let patches = ctx.patches()?;
    let installation = ctx.installation()?;
    let store = AppInfoStore::open(&installation.appinfo_path)?;
    let library = load_library(&installation)?;
    let need_icons = out.json
        || patches
            .apps
            .values()
            .any(|p| p.enabled && p.artwork.contains_key(&ArtworkSlot::Icon));
    let mut catalog = AppCatalog::load_store(
        &store,
        &patches,
        Some(&library),
        need_icons.then_some(installation.librarycache_dir.as_path()),
        &ctx.languages(),
    )?;
    if patches.has_enabled_artwork() {
        let grid = if patches.has_enabled_grid_artwork() {
            resolve_steam_account(&installation.root, ctx.preferred_account_id())?
                .map(|a| a.grid_dir)
        } else {
            None
        };
        match &ctx.source {
            PatchSource::Profile { store, .. } => {
                catalog.set_artwork_context(store.artwork_store(), grid, &patches)
            }
            PatchSource::File(_) => catalog.set_grid_dir(grid, &patches),
        }
    }
    let filter = CatalogFilter {
        query: args.query,
        app_type: args.app_type,
        installed_only: args.installed_only,
        modified_only: args.modified_only,
        launchable_only: args.launchable_only,
        sort_by: match args.sort {
            ListSort::Appid => CatalogSort::AppIdAsc,
            ListSort::Name => CatalogSort::NameAsc,
            ListSort::Modified => CatalogSort::ModifiedFirst,
            ListSort::Installed => CatalogSort::InstalledFirst,
        },
    };
    let rows: Vec<_> = catalog
        .filter(&filter)
        .into_iter()
        .take(args.limit.unwrap_or(usize::MAX))
        .map(|entry| AppSummary {
            appid: entry.appid,
            name: entry.name.as_deref(),
            localized_name: entry.localized_name.as_deref(),
            app_type: entry.app_type.as_deref(),
            launchable: entry.launchable,
            installed: entry.installed,
            size_on_disk: entry.size_on_disk,
            icon_path: entry.icon_path.as_deref(),
            has_patch: entry.patch_state != PatchState::None,
            patch_state: match entry.patch_state {
                PatchState::Enabled => "enabled",
                PatchState::Pending => "pending",
                PatchState::Disabled => "disabled",
                PatchState::None => "-",
            },
        })
        .collect();

    out.show(&rows, |w| {
        writeln!(
            w,
            "{:>10} | {:<12} | INSTALLED | PATCH    | NAME",
            "APPID", "TYPE"
        )?;
        for row in &rows {
            writeln!(
                w,
                "{:>10} | {:<12} | {:<9} | {:<8} | {}",
                row.appid,
                row.app_type.unwrap_or("-"),
                if row.installed { "yes" } else { "-" },
                row.patch_state,
                row.localized_name.or(row.name).unwrap_or("-")
            )?;
        }
        Ok(())
    })
}

#[derive(Serialize)]
struct Inspection<'a> {
    #[serde(flatten)]
    metadata: AppMetadataView,
    patch_enabled: Option<bool>,
    installed: bool,
    install_folder: Option<&'a Path>,
    size_on_disk: Option<u64>,
    #[serde(flatten)]
    preview: ArtworkPreview,
    artwork_overrides: Option<&'a std::collections::BTreeMap<ArtworkSlot, ArtworkPatch>>,
}

pub fn inspect(
    ctx: &Context<'_>,
    appid: u32,
    with_patch: bool,
    raw: bool,
    out: Output<'_>,
) -> Result<(), CliError> {
    // Unpatched raw inspection works even when the default patch file needs repair.
    let patches = (!raw || with_patch || ctx.paths.profile.is_some())
        .then(|| ctx.patches())
        .transpose()?;
    let patch = patches.as_ref().and_then(|set| set.apps.get(&appid));
    let installation = ctx.installation()?;
    let store = AppInfoStore::open(&installation.appinfo_path)?;
    let vdf = load_app(&store, appid, patch.filter(|_| with_patch))?;
    if raw {
        return out.show(&vdf, |w| output::tree(w, &vdf, 0));
    }
    let library = load_library(&installation)?;
    let folder = library.install_folder_for_app(appid);
    let view = Inspection {
        metadata: extract_metadata(appid, &vdf),
        patch_enabled: patch.map(|p| p.enabled),
        installed: folder.is_some(),
        install_folder: folder.map(|f| f.path.as_path()),
        size_on_disk: folder.and_then(|f| f.apps.get(&appid).copied()),
        preview: artwork::preview(ctx, &installation, appid, &vdf, patch)?,
        artwork_overrides: patch.map(|p| &p.artwork),
    };
    out.show(&view, |w| {
        let status = match view.patch_enabled {
            Some(true) => "enabled",
            Some(false) => "disabled",
            None => "none",
        };
        let app = &view.metadata;
        writeln!(w, "AppID: {appid}    Patch: {status}")?;
        writeln!(
            w,
            "Installed: {}",
            if view.installed { "yes" } else { "no" }
        )?;
        if let Some(path) = view.install_folder {
            writeln!(w, "Install folder: {}", path.display())?;
        }
        if let Some(size) = view.size_on_disk {
            output::size_on_disk(w, size)?;
        }
        for (key, value) in [
            ("Name", &app.name),
            ("Sort as", &app.sort_as),
            ("Type", &app.app_type),
            ("Developer", &app.developer),
            ("Publisher", &app.publisher),
            ("OS", &app.oslist),
            ("Install directory", &app.installdir),
            ("Icon", &app.icon),
            ("Controller support", &app.controller_support),
            ("Release state", &app.release_state),
        ] {
            writeln!(w, "{key}: {}", value.as_deref().unwrap_or("-"))?;
        }
        for (key, number) in [
            ("Parent AppID", app.parent_appid.map(i64::from)),
            ("Steam release date", app.steam_release_date.map(i64::from)),
            (
                "Original release date",
                app.original_release_date.map(i64::from),
            ),
        ] {
            let value = number.map_or_else(|| "-".to_owned(), |n| n.to_string());
            writeln!(w, "{key}: {value}")?;
        }
        if !app.localized_names.is_empty() {
            writeln!(w, "Localized names:")?;
            for (language, name) in &app.localized_names {
                writeln!(w, "  {language}: {name}")?;
            }
        }
        if view.preview.artwork == AppArtwork::default() {
            writeln!(w, "Artwork: none")?;
        } else {
            writeln!(w, "Artwork:")?;
            for (key, path) in [
                ("icon", &view.preview.artwork.icon),
                ("header", &view.preview.artwork.header),
                ("hero", &view.preview.artwork.hero),
                ("logo", &view.preview.artwork.logo),
                ("capsule", &view.preview.artwork.capsule),
            ] {
                if let Some(path) = path {
                    writeln!(w, "  {key}: {}", path.display())?;
                }
            }
        }
        if let Some(account) = &view.preview.active_account {
            writeln!(w, "Steam account: {}", account.account_id)?;
        }
        if patch.is_some_and(|p| !p.artwork.is_empty())
            || view.preview.custom_grid != Default::default()
        {
            artwork::print_slots(w, &artwork::slots(&view.preview, patch))?;
        }
        output::launch_entries(w, &app.launch_entries)
    })
}
