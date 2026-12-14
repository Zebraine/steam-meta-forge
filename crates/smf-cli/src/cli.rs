use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum, builder::NonEmptyStringValueParser};
use smf_core::ArtworkSlot;

use crate::paths::Paths;

#[derive(Parser)]
#[command(
    name = "smf",
    version,
    about = "Inspect and patch Steam app metadata (v40–v42)"
)]
pub struct Cli {
    #[command(flatten)]
    pub(crate) paths: Paths,
    /// Write machine-readable JSON to stdout.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Check the local cache, Steam processes, patches and backups.
    Doctor,
    /// List, filter and sort apps in the cache.
    List(ListArgs),
    /// Show an app's metadata and launch entries.
    Inspect {
        appid: u32,
        /// Preview the enabled patch in memory.
        #[arg(long)]
        with_patch: bool,
        /// Display the complete typed VDF tree.
        #[arg(long)]
        raw: bool,
    },
    /// Manage patch profiles in the configuration directory.
    #[command(subcommand)]
    Profile(ProfileCommand),
    /// Manage custom Steam library artwork in a profile.
    #[command(subcommand)]
    Artwork(ArtworkCommand),
    /// Configure the Steam account used for custom artwork.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Edit patches without writing the Steam cache.
    #[command(subcommand)]
    Patch(PatchCommand),
    /// Preview changes from all enabled patches.
    Diff,
    /// Apply enabled patches to the cache.
    Apply(ApplyArgs),
    /// List or restore cache backups.
    #[command(subcommand)]
    Backup(BackupCommand),
}

#[derive(Args)]
pub struct ListArgs {
    /// Search AppID, names, developer or publisher (case-insensitive).
    #[arg(long, value_name = "TEXT")]
    pub query: Option<String>,
    /// Filter by common.type (case-insensitive).
    #[arg(long, value_name = "TYPE")]
    pub app_type: Option<String>,
    /// Only show apps with a configured patch, including disabled patches.
    #[arg(long)]
    pub modified_only: bool,
    /// Only show apps present in Steam's library index.
    #[arg(long)]
    pub installed_only: bool,
    /// Only show named, launchable library apps with a configured executable.
    #[arg(long)]
    pub launchable_only: bool,
    /// Sort by ID or name, or put modified or installed apps first.
    #[arg(long, value_enum, default_value = "appid")]
    pub sort: ListSort,
    #[arg(long, value_name = "N")]
    pub limit: Option<usize>,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ListSort {
    Appid,
    Name,
    Modified,
    Installed,
}

#[derive(Subcommand)]
pub enum ProfileCommand {
    /// List all profiles and their patch counts.
    List,
    /// Show the active profile.
    Current,
    /// Make a profile active.
    Use { id: String },
    /// Create an empty profile.
    Create {
        id: String,
        #[arg(long, value_name = "DISPLAY_NAME")]
        name: Option<String>,
    },
    /// Copy a profile and its patches.
    Clone {
        from_id: String,
        new_id: String,
        #[arg(long, value_name = "DISPLAY_NAME")]
        name: Option<String>,
    },
    /// Rename a profile, preserving its active status.
    Rename {
        old_id: String,
        new_id: String,
        #[arg(long, value_name = "DISPLAY_NAME")]
        name: Option<String>,
    },
    /// Delete an inactive profile.
    Delete { id: String },
    /// Export JSON or a self-contained .smf.zip bundle including managed artwork.
    Export { id: String, dest: PathBuf },
    /// Import a JSON profile or ZIP bundle.
    Import {
        src: PathBuf,
        id: String,
        /// Replace an existing profile.
        #[arg(long)]
        overwrite: bool,
    },
}

#[derive(Args)]
pub struct ApplyArgs {
    /// Suppress all successful output, including JSON.
    #[arg(short, long)]
    pub silent: bool,
    /// Allow writing while Steam is running.
    #[arg(long)]
    pub force: bool,
    /// Skip the automatic backup for this run.
    #[arg(long)]
    pub no_backup: bool,
    /// Rebuild string tables in changed files.
    #[arg(long)]
    pub compact: bool,
}

#[derive(Subcommand)]
pub enum ArtworkCommand {
    /// Show current and effective artwork for all five slots.
    List { appid: u32 },
    /// Copy an icon, capsule, hero, logo or header image into the managed store.
    Set {
        appid: u32,
        slot: ArtworkSlot,
        image_path: PathBuf,
    },
    /// Remove both custom grid files for this slot on the next apply.
    Clear { appid: u32, slot: ArtworkSlot },
    /// Discard this profile's artwork override without modifying Steam.
    Revert { appid: u32, slot: ArtworkSlot },
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Select an account or return to automatic selection.
    #[command(group(clap::ArgGroup::new("selection").required(true).args(["steam_account", "clear_steam_account"])))]
    Set {
        #[arg(long, value_name = "ID")]
        steam_account: Option<String>,
        #[arg(long)]
        clear_steam_account: bool,
    },
}

#[derive(Subcommand)]
pub enum BackupCommand {
    /// List backups with the newest first.
    List,
    /// Restore a backup by ID or select the newest one.
    #[command(group(clap::ArgGroup::new("source").required(true).args(["backup_id", "latest"])))]
    Restore {
        /// ID from 'smf backup list'.
        backup_id: Option<String>,
        /// Select the newest backup.
        #[arg(long)]
        latest: bool,
        /// Allow restoring while Steam is running.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub enum PatchCommand {
    /// List configured patches.
    List,
    /// Set one or more metadata fields or edit the patch note.
    SetMeta {
        appid: u32,
        #[command(flatten)]
        fields: Box<MetaFields>,
    },
    /// Set a typed value at an exact VDF path.
    #[command(override_usage = "smf patch set [OPTIONS] <APPID> --path <SEG>... --value <VAL>")]
    Set {
        appid: u32,
        #[command(flatten)]
        path: FieldPath,
        #[arg(long, value_name = "VAL", allow_negative_numbers = true)]
        value: String,
        #[arg(long, value_enum, default_value = "string")]
        value_type: ValueType,
    },
    /// Remove a field at an exact VDF path when applied.
    #[command(override_usage = "smf patch unset [OPTIONS] <APPID> --path <SEG>...")]
    Unset {
        appid: u32,
        #[command(flatten)]
        path: FieldPath,
    },
    /// Show launch entries after applying enabled patches in memory.
    LaunchList { appid: u32 },
    /// Add a launch entry, or update the supplied fields of an existing ID.
    LaunchAdd(LaunchArgs),
    /// Remove an entry from the effective launch menu.
    LaunchRemove { appid: u32, entry_id: String },
    /// Enable an existing patch.
    Enable { appid: u32 },
    /// Disable an existing patch.
    Disable { appid: u32 },
    /// Delete a patch from the patch file.
    Drop { appid: u32 },
}

#[derive(Args)]
pub struct FieldPath {
    /// Place APPID before --path. Use appinfo/common/name, space-separated
    /// segments or repeated --path. A single key stays at the root.
    #[arg(
        long, required = true, num_args = 1.., value_delimiter = '/', value_name = "SEG",
        value_parser = NonEmptyStringValueParser::new()
    )]
    pub path: Vec<String>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ValueType {
    String,
    Int32,
    Float32,
    Uint64,
    Pointer,
}

#[derive(Args)]
#[group(required = true, multiple = true)]
pub struct MetaFields {
    #[arg(long)]
    pub name: Option<String>,
    /// Set a client-language title. Repeat for additional languages.
    #[arg(long, value_name = "LANG=NAME", value_parser = parse_localized_name)]
    pub localized_name: Vec<(String, String)>,
    /// Delete a localized title from the cache when applied. Repeatable.
    #[arg(long, value_name = "LANG", value_parser = parse_language)]
    pub unset_localized_name: Vec<String>,
    /// Discard this profile's edit for one language. Repeatable.
    #[arg(long, value_name = "LANG", value_parser = parse_language)]
    pub revert_localized_name: Vec<String>,
    #[arg(long)]
    pub sort_as: Option<String>,
    #[arg(long)]
    pub developer: Option<String>,
    #[arg(long)]
    pub publisher: Option<String>,
    #[arg(long)]
    pub app_type: Option<String>,
    #[arg(long)]
    pub oslist: Option<String>,
    #[arg(long, allow_negative_numbers = true)]
    pub release_date: Option<i32>,
    #[arg(long, allow_negative_numbers = true)]
    pub original_release_date: Option<i32>,
    #[arg(long)]
    pub installdir: Option<String>,
    #[arg(long)]
    pub note: Option<String>,
}

fn parse_language(lang: &str) -> Result<String, &'static str> {
    if lang.is_empty() || lang.contains(['/', '\0']) {
        return Err("language must be nonempty and cannot contain '/' or NUL");
    }
    Ok(lang.to_owned())
}

fn parse_localized_name(input: &str) -> Result<(String, String), &'static str> {
    let (lang, name) = input.split_once('=').ok_or("expected LANG=NAME")?;
    Ok((parse_language(lang)?, name.to_owned()))
}

#[derive(Args)]
pub struct LaunchArgs {
    pub appid: u32,
    #[arg(long, value_name = "EXE", value_parser = NonEmptyStringValueParser::new())]
    pub executable: String,
    /// Defaults to the smallest unused non-negative integer.
    #[arg(long, value_parser = NonEmptyStringValueParser::new())]
    pub id: Option<String>,
    #[arg(long, allow_hyphen_values = true)]
    pub args: Option<String>,
    #[arg(long)]
    pub workingdir: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub launch_type: Option<String>,
    #[arg(long)]
    pub oslist: Option<String>,
    #[arg(long)]
    pub osarch: Option<String>,
    #[arg(long)]
    pub betakey: Option<String>,
    #[arg(long)]
    pub ownsdlc: Option<String>,
}
