use std::io::{self, Write};

use serde::Serialize;
use smf_core::{LaunchEntry, VdfMap, VdfValue};

use crate::CliError;

pub struct Output<'a> {
    pub writer: &'a mut dyn Write,
    pub json: bool,
}

impl Output<'_> {
    pub fn show(
        self,
        data: &(impl Serialize + ?Sized),
        human: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> Result<(), CliError> {
        if self.json {
            serde_json::to_writer(&mut *self.writer, data)?;
            writeln!(self.writer)?;
        } else {
            human(self.writer)?;
        }
        Ok(())
    }
}

pub fn tree(out: &mut dyn Write, map: &VdfMap, indent: usize) -> io::Result<()> {
    for (key, value) in map.entries() {
        write!(out, "{:indent$}{key:?}: ", "")?;
        match value {
            VdfValue::Map(child) => {
                writeln!(out, "Map")?;
                tree(out, child, indent + 2)?;
            }
            scalar => writeln!(out, "{scalar:?}")?,
        }
    }
    Ok(())
}

pub fn launch_entries(out: &mut dyn Write, entries: &[LaunchEntry]) -> io::Result<()> {
    writeln!(out, "Launch entries: {}", entries.len())?;
    for entry in entries {
        writeln!(out, "  [{}] {}", entry.id, entry.executable)?;
        for (key, value) in [
            ("Arguments", &entry.arguments),
            ("Working directory", &entry.workingdir),
            ("Description", &entry.description),
            ("Type", &entry.launch_type),
            ("OS", &entry.oslist),
            ("Architecture", &entry.osarch),
            ("Beta key", &entry.betakey),
            ("Owns DLC", &entry.ownsdlc),
        ] {
            if let Some(text) = value {
                writeln!(out, "    {key}: {text}")?;
            }
        }
        tree(out, &entry.extra_fields, 4)?;
    }
    Ok(())
}
