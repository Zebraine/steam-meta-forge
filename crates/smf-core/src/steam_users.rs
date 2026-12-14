use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{CoreError, TextVdfNode, parse_text_vdf};

const STEAM_ID_BASE: u64 = 76561197960265728;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct SteamAccount {
    pub account_id: String,
    pub steam_id64: Option<u64>,
    pub account_name: Option<String>,
    pub persona_name: Option<String>,
    pub most_recent: bool,
    pub timestamp: Option<u64>,
    pub grid_dir: PathBuf,
}

pub(crate) fn valid_account_id(id: &str) -> bool {
    !id.is_empty() && id != "0" && id.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn grid_dir(root: &Path, id: &str) -> PathBuf {
    root.join("userdata").join(id).join("config").join("grid")
}

impl SteamAccount {
    fn new(root: &Path, id: &str) -> Self {
        Self {
            account_id: id.to_owned(),
            steam_id64: None,
            account_name: None,
            persona_name: None,
            most_recent: false,
            timestamp: None,
            grid_dir: grid_dir(root, id),
        }
    }
}

pub fn discover_steam_accounts(steam_root: &Path) -> Result<Vec<SteamAccount>, CoreError> {
    let mut accounts = BTreeMap::new();
    let login = steam_root.join("config").join("loginusers.vdf");
    if login.try_exists()? {
        let data = parse_text_vdf(&fs::read_to_string(login)?)?;
        for (key, user) in data
            .get_ignore_ascii_case("users")
            .and_then(TextVdfNode::as_map)
            .unwrap_or_default()
        {
            let Ok(steam_id) = key.parse::<u64>() else {
                continue;
            };
            let Some(id) = steam_id
                .checked_sub(STEAM_ID_BASE)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n != 0)
            else {
                continue;
            };
            let field = |key| {
                user.get_ignore_ascii_case(key)
                    .and_then(TextVdfNode::as_str)
            };
            let id = id.to_string();
            let mut account = SteamAccount::new(steam_root, &id);
            account.steam_id64 = Some(steam_id);
            account.account_name = field("AccountName").map(str::to_owned);
            account.persona_name = field("PersonaName").map(str::to_owned);
            account.most_recent = field("MostRecent") == Some("1");
            account.timestamp = field("Timestamp").and_then(|s| s.parse().ok());
            accounts.insert(id, account);
        }
    }

    match fs::read_dir(steam_root.join("userdata")) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                if let Some(id) = entry.file_name().to_str()
                    && valid_account_id(id)
                    && entry.file_type()?.is_dir()
                {
                    accounts
                        .entry(id.to_owned())
                        .or_insert_with(|| SteamAccount::new(steam_root, id));
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut accounts: Vec<_> = accounts.into_values().collect();
    // Stable sort retains the BTreeMap's account ID order for ties.
    accounts.sort_by_key(|a| std::cmp::Reverse((a.most_recent, a.timestamp)));
    Ok(accounts)
}

pub fn resolve_steam_account(
    steam_root: &Path,
    preferred_account_id: Option<&str>,
) -> Result<Option<SteamAccount>, CoreError> {
    let mut accounts = discover_steam_accounts(steam_root)?.into_iter();
    match preferred_account_id {
        Some(id) => accounts
            .find(|a| a.account_id == id)
            .map(Some)
            .ok_or_else(|| CoreError::SteamAccountNotFound(id.to_owned())),
        None => Ok(accounts.next()),
    }
}
