use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{VdfMap, VdfValue};

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AppArtwork {
    pub icon: Option<PathBuf>,
    pub header: Option<PathBuf>,
    pub hero: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    pub capsule: Option<PathBuf>,
}

// Validate both separator styles even when reading another platform's cache.
pub(crate) fn valid_component(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.contains(['/', '\\', ':', '\0'])
}

pub fn icon_filename(icon_hash: Option<&str>) -> Option<String> {
    let hash = icon_hash.filter(|s| valid_component(s))?;
    Some(format!("{hash}.jpg"))
}

pub fn icon_target_path(
    librarycache_dir: &Path,
    appid: u32,
    icon_hash: Option<&str>,
) -> Option<PathBuf> {
    let filename = icon_filename(icon_hash)?;
    Some(librarycache_dir.join(appid.to_string()).join(filename))
}

fn relative_file(dir: &Path, value: &VdfValue) -> Option<PathBuf> {
    let mut path = dir.to_owned();
    for component in value.as_str()?.split(['/', '\\']) {
        if !valid_component(component) {
            return None;
        }
        path.push(component);
    }
    if path.is_file()
        && path
            .canonicalize()
            .ok()?
            .starts_with(dir.canonicalize().ok()?)
    {
        Some(path)
    } else {
        None
    }
}

fn localized_file(dir: &Path, images: &[&VdfMap], preferred_langs: &[&str]) -> Option<PathBuf> {
    // Try both resolutions for each requested language before switching languages.
    for lang in preferred_langs.iter().copied().chain(["english"]) {
        for map in images {
            if let Some(path) = map
                .get_ignore_ascii_case(lang)
                .and_then(|v| relative_file(dir, v))
            {
                return Some(path);
            }
        }
    }
    images
        .iter()
        .flat_map(|map| map.entries())
        .find_map(|(_, v)| relative_file(dir, v))
}

pub fn resolve_app_icon(
    librarycache_dir: &Path,
    appid: u32,
    icon_hash: Option<&str>,
) -> Option<PathBuf> {
    if let Some(hash) = icon_hash.filter(|s| valid_component(s)) {
        let dir = librarycache_dir.join(appid.to_string());
        for ext in ["jpg", "png", "ico"] {
            let path = dir.join(format!("{hash}.{ext}"));
            // A hash selects a direct child. One metadata lookup also excludes symlinks.
            if path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
                return Some(path);
            }
        }
    }
    let flat = librarycache_dir.join(format!("{appid}_icon.jpg"));
    flat.is_file().then_some(flat)
}

pub fn resolve_app_artwork(
    librarycache_dir: &Path,
    appid: u32,
    vdf: &VdfMap,
    preferred_langs: &[&str],
) -> AppArtwork {
    let dir = librarycache_dir.join(appid.to_string());
    let common = vdf
        .get_path(&["appinfo", "common"])
        .and_then(VdfValue::as_map);
    let asset = |key: &str| {
        let block = common?.get_path(&["library_assets_full", key])?.as_map()?;
        let images: Vec<_> = ["image", "image2x"]
            .iter()
            .filter_map(|k| block.get(k)?.as_map())
            .collect();
        localized_file(&dir, &images, preferred_langs)
    };
    let header_image = || {
        let map = common?.get("header_image")?.as_map()?;
        localized_file(&dir, &[map], preferred_langs)
    };
    let fallback = |names: &[&str], flat: &str| {
        names
            .iter()
            .map(|name| dir.join(name))
            .chain(std::iter::once_with(|| {
                librarycache_dir.join(format!("{appid}_{flat}"))
            }))
            .find(|path| path.is_file())
    };
    let icon = common
        .and_then(|m| m.get("icon"))
        .and_then(VdfValue::as_str);
    AppArtwork {
        icon: resolve_app_icon(librarycache_dir, appid, icon),
        hero: asset("library_hero").or_else(|| fallback(&["library_hero.jpg"], "library_hero.jpg")),
        logo: asset("library_logo").or_else(|| fallback(&["logo.png"], "logo.png")),
        header: asset("library_header")
            .or_else(header_image)
            .or_else(|| fallback(&["library_header.jpg", "header.jpg"], "header.jpg")),
        capsule: asset("library_capsule").or_else(|| {
            fallback(
                &["library_capsule.jpg", "library_600x900.jpg"],
                "library_600x900.jpg",
            )
        }),
    }
}
