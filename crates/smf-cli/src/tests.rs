use std::{ffi::OsString, path::Path};

use clap::Parser;
use smf_core::{PatchOp, PatchSet, VdfMap, VdfValue};

use super::{
    Cli, CliError, run_to,
    support::{cache, steam_root},
};

fn execute(home: &Path, args: &[&str]) -> Result<Vec<u8>, CliError> {
    let argv = [
        OsString::from("smf"),
        "--appinfo".into(),
        steam_root(home).into(),
        "--patches".into(),
        home.join("patches.json").into(),
        "--backups".into(),
        home.join("backups").into(),
        "--json".into(),
    ];
    let cli = Cli::try_parse_from(argv.into_iter().chain(args.iter().map(OsString::from))).unwrap();
    let mut output = Vec::new();
    run_to(cli, &mut output)?;
    Ok(output)
}

#[test]
fn typed_values_round_trip_through_the_raw_view() {
    let (home, store) = cache();
    let mut expected = store.load_app(286).unwrap().unwrap().1;
    for (kind, input, value) in [
        ("string", "01", VdfValue::String("01".into())),
        ("int32", "-17", VdfValue::Int32(-17)),
        ("uint64", "18446744073709551615", VdfValue::Uint64(u64::MAX)),
        ("pointer", "4294967295", VdfValue::Pointer(u32::MAX)),
        ("float32", "-2.25", VdfValue::Float32(-2.25)),
    ] {
        execute(
            home.path(),
            &[
                "patch",
                "set",
                "286",
                "--path",
                kind,
                "--value",
                input,
                "--value-type",
                kind,
            ],
        )
        .unwrap();
        expected.set(kind, value);
    }
    let bytes = execute(home.path(), &["inspect", "286", "--raw", "--with-patch"]).unwrap();
    assert_eq!(serde_json::from_slice::<VdfMap>(&bytes).unwrap(), expected);
    assert_ne!(store.load_app(286).unwrap().unwrap().1, expected);
}

#[test]
fn all_path_syntaxes_target_the_same_operation() {
    let (home, _) = cache();
    for args in [
        &[
            "patch",
            "set",
            "286",
            "--path",
            "appinfo/common/name",
            "--value",
            "One",
        ][..],
        &[
            "patch", "set", "286", "--path", "appinfo", "common", "name", "--value", "Two",
        ],
        &[
            "patch", "unset", "286", "--path", "appinfo", "--path", "common", "--path", "name",
        ],
    ] {
        execute(home.path(), args).unwrap();
    }
    let patches = PatchSet::load_from_file(&home.path().join("patches.json")).unwrap();
    assert!(
        matches!(patches.apps[&286].ops.as_slice(), [PatchOp::Remove { path }] if path == &["appinfo", "common", "name"])
    );
}

#[test]
fn missing_app_errors_identify_the_requested_app() {
    let (home, _) = cache();
    // 0 hashes to an existing shard, 142 to an absent one.
    for id in [0, 142] {
        let err = execute(home.path(), &["inspect", &id.to_string()]).unwrap_err();
        assert!(matches!(err, CliError::MissingApp(appid) if appid == id));
    }
}
