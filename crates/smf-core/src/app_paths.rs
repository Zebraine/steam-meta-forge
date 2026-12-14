use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

use crate::CoreError;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Platform {
    Linux,
    MacOs,
    Windows,
}

const PLATFORM: Platform = if cfg!(target_os = "windows") {
    Platform::Windows
} else if cfg!(target_os = "macos") {
    Platform::MacOs
} else {
    Platform::Linux
};

#[derive(Clone, Copy)]
enum Directory {
    Config,
    Backups,
}

pub fn default_config_dir() -> Result<PathBuf, CoreError> {
    resolve_dir(PLATFORM, Directory::Config, env::var_os)
}

pub fn default_backups_dir() -> Result<PathBuf, CoreError> {
    resolve_dir(PLATFORM, Directory::Backups, env::var_os)
}

fn is_absolute_for(platform: Platform, path: &Path) -> bool {
    if (platform == Platform::Windows) == cfg!(windows) {
        return path.is_absolute();
    }
    // Cross-platform tests need the simulated platform's notion of an absolute path.
    let bytes = path.as_os_str().as_encoded_bytes();
    match platform {
        Platform::Windows => {
            matches!(bytes, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
                || bytes.starts_with(br"\\")
                || bytes.starts_with(b"//")
        }
        _ => bytes.starts_with(b"/"),
    }
}

fn resolve_dir(
    platform: Platform,
    directory: Directory,
    lookup: impl Fn(&'static str) -> Option<OsString>,
) -> Result<PathBuf, CoreError> {
    let path = |key| lookup(key).filter(|s| !s.is_empty()).map(PathBuf::from);
    let absolute = |key| path(key).filter(|p| is_absolute_for(platform, p));
    let app_data =
        |folder: &str| absolute("USERPROFILE").map(|home| home.join("AppData").join(folder));
    let missing = |vars: &str| io::Error::other(format!("set {vars} to locate steam-meta-forge"));

    let base = match (platform, directory) {
        (Platform::Windows, Directory::Config) => absolute("APPDATA")
            .or_else(|| app_data("Roaming"))
            .ok_or_else(|| missing("APPDATA or USERPROFILE"))?,
        (Platform::Windows, Directory::Backups) => absolute("LOCALAPPDATA")
            .or_else(|| absolute("APPDATA"))
            .or_else(|| app_data("Local"))
            .ok_or_else(|| missing("LOCALAPPDATA, APPDATA or USERPROFILE"))?,
        (_, directory) => {
            let xdg = match directory {
                Directory::Config => "XDG_CONFIG_HOME",
                Directory::Backups => "XDG_DATA_HOME",
            };
            absolute(xdg)
                .or_else(|| {
                    let home = path("HOME")?;
                    Some(match (platform, directory) {
                        (Platform::MacOs, _) => home.join("Library").join("Application Support"),
                        (_, Directory::Config) => home.join(".config"),
                        (_, Directory::Backups) => home.join(".local").join("share"),
                    })
                })
                .ok_or_else(|| missing(&format!("{xdg} or HOME")))?
        }
    };
    let root = base.join("steam-meta-forge");
    Ok(match directory {
        Directory::Config => root,
        Directory::Backups => root.join("backups"),
    })
}

#[cfg(test)]
mod tests {
    use super::{Directory::*, Platform::*, *};

    fn resolve(
        platform: Platform,
        directory: Directory,
        vars: &[(&str, &str)],
    ) -> Result<PathBuf, CoreError> {
        resolve_dir(platform, directory, |key| {
            vars.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.into())
        })
    }

    fn check_dirs(platform: Platform, vars: &[(&str, &str)], config: &Path, data: &Path) {
        assert_eq!(
            resolve(platform, Config, vars).unwrap(),
            config.join("steam-meta-forge")
        );
        assert_eq!(
            resolve(platform, Backups, vars).unwrap(),
            data.join("steam-meta-forge").join("backups")
        );
    }

    #[test]
    fn unix_prefers_absolute_xdg_paths_and_uses_native_home_fallbacks() {
        for platform in [Linux, MacOs] {
            let vars = [
                ("HOME", "/user"),
                ("XDG_CONFIG_HOME", "/cfg"),
                ("XDG_DATA_HOME", "/data"),
            ];
            check_dirs(platform, &vars, Path::new("/cfg"), Path::new("/data"));
            check_dirs(platform, &vars[1..], Path::new("/cfg"), Path::new("/data"));
        }
        let vars = [
            ("HOME", "/user"),
            ("XDG_CONFIG_HOME", "relative"),
            ("XDG_DATA_HOME", ""),
        ];
        let home = Path::new("/user");
        check_dirs(
            Linux,
            &vars,
            &home.join(".config"),
            &home.join(".local").join("share"),
        );
        let support = home.join("Library").join("Application Support");
        check_dirs(MacOs, &vars, &support, &support);
    }

    #[test]
    fn windows_prefers_roaming_config_and_local_data_then_falls_back_to_profile() {
        let vars = [
            ("LOCALAPPDATA", r"\\server\share\local"),
            ("APPDATA", r"D:\roaming"),
            ("USERPROFILE", r"C:\Users\Alice"),
        ];
        let roaming = Path::new(vars[1].1);
        check_dirs(Windows, &vars, roaming, Path::new(vars[0].1));
        check_dirs(Windows, &vars[1..], roaming, roaming);
        let appdata = Path::new(vars[2].1).join("AppData");
        let vars = [
            ("APPDATA", "D:relative"),
            ("LOCALAPPDATA", r"\rooted"),
            vars[2],
        ];
        check_dirs(
            Windows,
            &vars,
            &appdata.join("Roaming"),
            &appdata.join("Local"),
        );
    }

    #[test]
    fn missing_roots_report_the_relevant_environment_variables() {
        for (directory, xdg) in [(Config, "XDG_CONFIG_HOME"), (Backups, "XDG_DATA_HOME")] {
            for platform in [Linux, MacOs] {
                let vars = [("HOME", ""), (xdg, "relative"), ("APPDATA", r"C:\other")];
                let CoreError::Io(error) = resolve(platform, directory, &vars).unwrap_err() else {
                    panic!("expected an I/O error");
                };
                let message = error.to_string();
                assert!(message.contains(xdg) && message.contains("HOME"));
            }
            let vars = [
                ("HOME", "/user"),
                (xdg, "/data"),
                ("USERPROFILE", "relative"),
            ];
            let error = resolve(Windows, directory, &vars).unwrap_err().to_string();
            assert!(error.contains("APPDATA") && error.contains("USERPROFILE"));
            assert_eq!(error.contains("LOCALAPPDATA"), matches!(directory, Backups));
        }
    }
}
