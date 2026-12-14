use clap::{Args, Parser, Subcommand, ValueEnum, builder::NonEmptyStringValueParser};

use crate::paths::Paths;

#[derive(Parser)]
#[command(
    name = "smf",
    version,
    about = "Inspect and patch Steam v42 app metadata"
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
    /// List apps in the cache, ordered by AppID.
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
    /// Manage the patch file without writing the Steam cache.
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
    /// Match part of an AppID or name (case-insensitive).
    #[arg(long, value_name = "TEXT")]
    pub query: Option<String>,
    /// Filter by common.type (case-insensitive).
    #[arg(long, value_name = "TYPE")]
    pub app_type: Option<String>,
    /// Only show apps with a configured patch, including disabled patches.
    #[arg(long)]
    pub modified_only: bool,
    #[arg(long, value_name = "N")]
    pub limit: Option<usize>,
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
    /// Rebuild string tables in changed shards.
    #[arg(long)]
    pub compact: bool,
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
        fields: MetaFields,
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
