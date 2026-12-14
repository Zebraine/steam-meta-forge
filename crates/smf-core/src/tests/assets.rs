use std::{
    fs,
    path::{Path, PathBuf},
};

use tempfile::tempdir;

use super::text;
use crate::{AppArtwork, VdfMap, resolve_app_artwork, resolve_app_icon};

fn file(root: &Path, name: &str) -> PathBuf {
    let mut path = root.to_owned();
    path.extend(name.split('/'));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, []).unwrap();
    path
}

fn image(map: &mut VdfMap, key: &str, resolution: &str, lang: &str, path: &str) {
    map.set_path(
        &[
            "appinfo",
            "common",
            "library_assets_full",
            key,
            resolution,
            lang,
        ],
        text(path),
    )
    .unwrap();
}

#[test]
fn modern_art_prioritizes_locale_then_resolution_and_existing_files() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let mut map = VdfMap::new();
    map.set_path(&["appinfo", "common", "icon"], text("abcdef"))
        .unwrap();
    image(&mut map, "library_hero", "image", "english", "h/hero.jpg");
    image(&mut map, "library_hero", "image", "schinese", "h/zh.jpg");
    image(&mut map, "library_hero", "image2x", "schinese", "h/zh2.jpg");
    image(&mut map, "library_logo", "image", "dutch", "l/nl.png");
    image(&mut map, "library_logo", "image", "english", r"l\en.png");
    image(
        &mut map,
        "library_capsule",
        "image2x",
        "japanese",
        "c/jp.jpg",
    );
    image(&mut map, "library_header", "image", "english", "b/head.jpg");
    map.set_path(
        &["appinfo", "common", "header_image", "english"],
        text("old.jpg"),
    )
    .unwrap();
    let icon = file(root, "7/abcdef.png");
    let hero = file(root, "7/h/zh.jpg");
    let english = file(root, "7/h/hero.jpg");
    let high_res = file(root, "7/h/zh2.jpg");
    let logo = file(root, "7/l/en.png");
    let capsule = file(root, "7/c/jp.jpg");
    let header = file(root, "7/b/head.jpg");
    let old = file(root, "7/old.jpg");
    for name in [
        "7/l/nl.png",
        "7/logo.png",
        "7/library_hero.jpg",
        "7/header.jpg",
        "7_icon.jpg",
    ] {
        file(root, name);
    }
    let resolve = |langs: &[&str]| resolve_app_artwork(root, 7, &map, langs);
    assert_eq!(
        resolve(&["korean", "schinese"]),
        AppArtwork {
            icon: Some(icon),
            hero: Some(hero.clone()),
            logo: Some(logo),
            header: Some(header.clone()),
            capsule: Some(capsule),
        }
    );
    assert_eq!(resolve(&[]).hero, Some(english));
    fs::remove_file(hero).unwrap();
    fs::remove_file(header).unwrap();
    assert_eq!(resolve(&["SCHINESE"]).hero, Some(high_res));
    assert_eq!(resolve(&[]).header, Some(old));
}

#[test]
fn standard_filenames_precede_flat_files_and_skip_directories() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let flat = AppArtwork {
        icon: Some(file(root, "7_icon.jpg")),
        hero: Some(file(root, "7_library_hero.jpg")),
        logo: Some(file(root, "7_logo.png")),
        header: Some(file(root, "7_header.jpg")),
        capsule: Some(file(root, "7_library_600x900.jpg")),
    };
    let resolve = || resolve_app_artwork(root, 7, &VdfMap::new(), &[]);
    assert_eq!(resolve(), flat);
    fs::create_dir_all(root.join("7").join("library_header.jpg")).unwrap();
    let second = AppArtwork {
        hero: Some(file(root, "7/library_hero.jpg")),
        logo: Some(file(root, "7/logo.png")),
        header: Some(file(root, "7/header.jpg")),
        capsule: Some(file(root, "7/library_600x900.jpg")),
        ..flat
    };
    assert_eq!(resolve(), second);
    fs::remove_dir(root.join("7").join("library_header.jpg")).unwrap();
    let header = file(root, "7/library_header.jpg");
    assert_eq!(resolve().header, Some(header));
    let capsule = file(root, "7/library_capsule.jpg");
    assert_eq!(resolve().capsule, Some(capsule));
    for ext in ["ico", "png", "jpg"] {
        let icon = file(root, &format!("7/key.{ext}"));
        assert_eq!(resolve_app_icon(root, 7, Some("key")), Some(icon));
    }
}

#[test]
fn rejects_untrusted_paths_before_checking_fallbacks() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("7").join("sub")).unwrap();
    let secret = file(root, "secret.jpg");
    file(root, "7/secret.jpg");
    file(root, "7/.jpg");
    #[cfg(unix)]
    {
        file(root, r"7/..\secret.jpg");
        file(root, r"7/C:\secret.jpg");
        std::os::unix::fs::symlink(&secret, root.join("7").join("link")).unwrap();
        std::os::unix::fs::symlink(&secret, root.join("7").join("link.jpg")).unwrap();
    }
    for path in [
        "../secret.jpg",
        "sub/../secret.jpg",
        r"..\secret.jpg",
        r"C:\secret.jpg",
        "",
        "x\0y",
        secret.to_str().unwrap(),
        "link",
    ] {
        let mut map = VdfMap::new();
        image(&mut map, "library_header", "image", "english", path);
        map.set_path(
            &["appinfo", "common", "icon"],
            text(path.trim_end_matches(".jpg")),
        )
        .unwrap();
        assert_eq!(
            resolve_app_artwork(root, 7, &map, &[]),
            AppArtwork::default(),
            "{path:?}"
        );
    }
    let fallback = file(root, "7_icon.jpg");
    assert_eq!(resolve_app_icon(root, 7, Some("../secret")), Some(fallback));
}
