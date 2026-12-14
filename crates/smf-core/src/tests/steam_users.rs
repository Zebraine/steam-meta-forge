use std::fs;

use tempfile::tempdir;

use crate::{AppConfigState, CoreError, discover_steam_accounts, resolve_steam_account};

#[test]
fn accounts_merge_loginusers_and_userdata_and_resolve_in_steam_order() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    assert!(resolve_steam_account(root, None).unwrap().is_none());
    for id in ["0", "bad", "8", "9", "42"] {
        fs::create_dir_all(root.join("userdata").join(id)).unwrap();
    }
    fs::write(root.join("userdata/12"), []).unwrap();
    let fallback = resolve_steam_account(root, None).unwrap().unwrap();
    assert_eq!(fallback.account_id, "42");
    assert_eq!(fallback.steam_id64, None);

    fs::create_dir(root.join("config")).unwrap();
    fs::write(
        root.join("config/loginusers.vdf"),
        r#"
    "Users" {
        "76561197960265770" {
            "AccountName" "alice" "PersonaName" "Alice Smith"
            "MostRecent" "1" "TimeStamp" "23"
        }
        "76561197960265730" { "Timestamp" "41" }
        "76561197960265731" { "Timestamp" "40" }
        "1" {}
        "76561197960265728" {}
        "not-an-id" {}
    }"#,
    )
    .unwrap();
    let accounts = discover_steam_accounts(root).unwrap();
    assert_eq!(
        accounts
            .iter()
            .map(|a| a.account_id.as_str())
            .collect::<Vec<_>>(),
        ["42", "2", "3", "8", "9"]
    );
    let alice = &accounts[0];
    assert_eq!(alice.steam_id64, Some(76561197960265770));
    assert_eq!(alice.account_name.as_deref(), Some("alice"));
    assert_eq!(alice.persona_name.as_deref(), Some("Alice Smith"));
    assert!(alice.most_recent);
    assert_eq!(alice.timestamp, Some(23));
    assert_eq!(alice.grid_dir, root.join("userdata/42/config/grid"));
    assert_eq!(
        resolve_steam_account(root, None).unwrap().as_ref(),
        Some(alice)
    );
    assert_eq!(
        resolve_steam_account(root, Some("8")).unwrap().as_ref(),
        Some(&accounts[3])
    );
    assert!(matches!(
        resolve_steam_account(root, Some("7")),
        Err(CoreError::SteamAccountNotFound(_))
    ));
}

#[test]
fn account_setting_is_optional_and_cannot_contain_a_path() {
    let mut state: AppConfigState = serde_json::from_str(r#"{"schema_version":1}"#).unwrap();
    assert_eq!(state.steam_account_id, None);
    assert!(
        serde_json::to_value(&state)
            .unwrap()
            .get("steam_account_id")
            .is_none()
    );
    for id in ["", "0", "9/10", "../7", "-7", "１", " 43"] {
        state.steam_account_id = Some(id.to_owned());
        assert!(matches!(
            state.validate(),
            Err(CoreError::InvalidSetting(_))
        ));
    }
    state.steam_account_id = Some("43".into());
    state.validate().unwrap();
}
