use std::{
    io::{self, Write},
    path::PathBuf,
};

use smf_core::CoreError;
use thiserror::Error;

mod artwork;
mod catalog;
mod changes;
mod cli;
mod output;
mod patch;
mod paths;
mod profile;

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
#[cfg(test)]
mod tests;

pub use cli::Cli;
use cli::Command;
use output::Output;

#[derive(Debug, Error)]
pub enum CliError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Vdf(#[from] smf_vdf::VdfError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{}: {source}", path.display())]
    AtPath { path: PathBuf, source: CoreError },
    #[error("app {0} not found in the local cache")]
    MissingApp(u32),
    #[error("no patch configured for app {0}")]
    MissingPatch(u32),
    #[error("{0}")]
    Invalid(String),
}

pub fn run(args: Cli) -> Result<(), CliError> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    run_to(args, &mut stdout)?;
    Ok(stdout.flush()?)
}

fn run_to(args: Cli, writer: &mut dyn Write) -> Result<(), CliError> {
    let paths = &args.paths;
    paths.validate()?;
    let out = Output {
        writer,
        json: args.json,
    };
    match args.command {
        Command::Doctor => catalog::doctor(&paths.resolve()?, out),
        Command::List(filters) => catalog::list(&paths.resolve()?, filters, out),
        Command::Inspect {
            appid,
            with_patch,
            raw,
        } => catalog::inspect(&paths.resolve()?, appid, with_patch, raw, out),
        Command::Profile(command) => profile::run(&paths.profile_store()?, command, out),
        Command::Artwork(command) => artwork::run(&paths.resolve()?, command, out),
        Command::Config(command) => artwork::config(&paths.profile_store()?, command, out),
        Command::Patch(command) => patch::run(&paths.resolve()?, command, out),
        Command::Diff => changes::diff(&paths.resolve()?, out),
        Command::Apply(options) => changes::apply(&paths.resolve()?, options, out),
        Command::Backup(command) => changes::backup(paths, command, out),
    }
}
