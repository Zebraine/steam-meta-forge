use std::io::{self, Write};

use serde_json::json;
use smf_core::{CoreError, ProfileStore, ProfileSummary};

use crate::{CliError, cli::ProfileCommand, output::Output};

pub fn run(store: &ProfileStore, command: ProfileCommand, out: Output<'_>) -> Result<(), CliError> {
    let state = store.ensure_initialized()?;
    match command {
        ProfileCommand::List => {
            let profiles = store.list_profiles()?;
            out.show(&profiles, |w| table(w, &profiles))
        }
        ProfileCommand::Current => {
            let current = store
                .list_profiles()?
                .into_iter()
                .find(|p| p.active)
                .ok_or(CoreError::ProfileNotFound(state.active_profile))?;
            out.show(&current, |w| table(w, std::slice::from_ref(&current)))
        }
        ProfileCommand::Use { id } => {
            store.set_active_profile(&id)?;
            out.show(&json!({ "id": id, "active": true }), |w| {
                writeln!(w, "Active profile: {id}")
            })
        }
        ProfileCommand::Create { id, name } => {
            let profile = store.create_profile(&id, name.as_deref())?;
            out.show(&json!({ "id": id, "name": profile.name }), |w| {
                writeln!(w, "Created profile {id} ({}).", profile.name)
            })
        }
        ProfileCommand::Clone {
            from_id,
            new_id,
            name,
        } => {
            let profile = store.clone_profile(&from_id, &new_id, name.as_deref())?;
            out.show(
                &json!({ "from_id": from_id, "id": new_id, "name": profile.name }),
                |w| {
                    writeln!(
                        w,
                        "Cloned profile {from_id} to {new_id} ({}).",
                        profile.name
                    )
                },
            )
        }
        ProfileCommand::Rename {
            old_id,
            new_id,
            name,
        } => {
            store.rename_profile(&old_id, &new_id, name.as_deref())?;
            out.show(&json!({ "old_id": old_id, "id": new_id }), |w| {
                writeln!(w, "Renamed profile {old_id} to {new_id}.")
            })
        }
        ProfileCommand::Delete { id } => {
            store.delete_profile(&id)?;
            out.show(&json!({ "id": id, "deleted": true }), |w| {
                writeln!(w, "Deleted profile {id}.")
            })
        }
        ProfileCommand::Export { id, dest } => {
            store.export_profile(&id, &dest)?;
            out.show(&json!({ "id": id, "dest": dest.to_string_lossy() }), |w| {
                writeln!(w, "Exported profile {id} to {}.", dest.display())
            })
        }
        ProfileCommand::Import { src, id, overwrite } => {
            let profile = store.import_profile(&src, &id, overwrite)?;
            out.show(
                &json!({ "id": id, "name": profile.name, "src": src.to_string_lossy() }),
                |w| writeln!(w, "Imported profile {id} from {}.", src.display()),
            )
        }
    }
}

fn table(w: &mut dyn Write, profiles: &[ProfileSummary]) -> io::Result<()> {
    writeln!(w, "{:<16} | ACTIVE | {:>5} | ENABLED | NAME", "ID", "APPS")?;
    for p in profiles {
        writeln!(
            w,
            "{:<16} | {:<6} | {:>5} | {:>7} | {}",
            p.id,
            if p.active { "yes" } else { "-" },
            p.app_count,
            p.enabled_app_count,
            p.name
        )?;
    }
    Ok(())
}
