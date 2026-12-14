use crate::editor::{OS_LIST, OS_OPTIONS};
use smf_core::{AppDlcInfo, CoreError, SteamInstallKind, ThemeAppearance, ThemePreset, UiLanguage};

// Each entry produces a typed field for both languages. Missing translations
// are compile errors, and views never need string keys or a global locale.
macro_rules! strings {
    ($($field:ident: $en:literal, $zh:literal;)+) => {
        pub struct Strings {
            pub language: UiLanguage,
            $(pub $field: &'static str,)+
        }

        pub const EN: Strings = Strings { language: UiLanguage::En, $($field: $en,)+ };
        const ZH: Strings = Strings { language: UiLanguage::ZhCn, $($field: $zh,)+ };

        #[test]
        fn every_translation_is_distinct_and_nonempty() {
            let en = tr(UiLanguage::En);
            let zh = tr(UiLanguage::ZhCn);
            $(
                assert!(!en.$field.trim().is_empty() && !zh.$field.trim().is_empty());
                assert_ne!(en.$field, zh.$field, stringify!($field));
            )+
        }
    }
}

pub fn tr(language: UiLanguage) -> &'static Strings {
    match language {
        UiLanguage::En => &EN,
        UiLanguage::ZhCn => &ZH,
    }
}

impl Strings {
    pub fn zh(&self) -> bool {
        self.language == UiLanguage::ZhCn
    }

    // Preserve paths and low-level diagnostics from the OS and VDF decoder.
    pub fn error(&self, error: &CoreError) -> String {
        if !self.zh() {
            return error.to_string();
        }
        match error {
            CoreError::SteamNotFound => self.no_steam.into(),
            CoreError::SteamRunning { pids } => format!("Steam 正在运行（进程 ID {pids:?}）"),
            CoreError::InvalidProfileId(id) => format!("配置 ID 无效（{id:?}）"),
            CoreError::ProfileAlreadyExists(id) => format!("配置“{id}”已存在。"),
            CoreError::ProfileNotFound(id) => format!("找不到配置“{id}”。"),
            CoreError::CannotDeleteProfile(_) => {
                "无法删除唯一或当前使用的配置。请先切换到其他配置。".into()
            }
            CoreError::InvalidBackupId(id) => format!("备份 ID 无效（{id:?}）"),
            CoreError::BackupNotFound(path) => format!("找不到备份 {}", path.display()),
            CoreError::InvalidBackup(message) => format!("AppInfo 备份无效 · {message}"),
            CoreError::BackupCorrupted { shard, reason } => {
                format!("备份分片 {shard:02x} 已损坏 · {reason}")
            }
            CoreError::InvalidPatch(message) => format!("补丁无效 · {message}"),
            CoreError::InvalidSetting(message) => format!("设置无效 · {message}"),
            CoreError::InvalidTextVdf(message) => format!("VDF 文本无效 · {message}"),
            CoreError::UnsupportedConfigSchema { version } => {
                format!("不支持配置格式版本 {version}")
            }
            CoreError::UnsupportedPatchSchema { version } => {
                format!("不支持补丁格式版本 {version}")
            }
            CoreError::AppInfoVersionMismatch { expected, found } => {
                format!("AppInfo 格式不匹配，需要 {expected:?}，实际为 {found:?}")
            }
            CoreError::SteamAccountNotFound(id) => {
                if id.bytes().all(|b| b.is_ascii_digit()) {
                    format!("找不到 Steam 账号 {id}。请在设置中重新选择账号。")
                } else {
                    self.no_account.into()
                }
            }
            CoreError::InvalidArtwork(message) if message.contains("32 MiB") => {
                "图片超过 32 MiB 的大小限制。".into()
            }
            CoreError::InvalidArtwork(message)
                if message.ends_with("has no Steam icon hash in appinfo") =>
            {
                format!(
                    "{} · {}",
                    message.split_whitespace().nth(1).unwrap_or_default(),
                    self.no_icon_hash
                )
            }
            CoreError::InvalidArtwork(message) => format!("图片无效 · {message}"),
            CoreError::Image(_) => {
                "无法读取图片。请检查文件是否损坏，支持 PNG、JPEG、WebP、BMP 和 GIF。".into()
            }
            CoreError::Zip(message) => format!("无法处理 ZIP 配置包 · {message}"),
            CoreError::Io(message) => format!("文件读写失败 · {message}"),
            CoreError::Json(message) => format!("JSON 格式无效 · {message}"),
            CoreError::Vdf(_) => error.to_string(),
        }
    }

    pub fn installation(&self, kind: SteamInstallKind) -> &'static str {
        match kind {
            SteamInstallKind::Native => self.native,
            SteamInstallKind::Custom => self.custom,
            SteamInstallKind::Flatpak => "Flatpak",
            SteamInstallKind::Snap => "Snap",
            SteamInstallKind::MacOsDefault => self.mac_default,
            SteamInstallKind::WindowsRegistry => self.win_registry,
            SteamInstallKind::WindowsDefault => self.win_default,
        }
    }

    pub fn preset_labels(
        &self,
        preset: ThemePreset,
        appearance: ThemeAppearance,
    ) -> (&'static str, &'static str) {
        use ThemePreset::*;
        let (name, dark, light) = match preset {
            Steam => (self.steam_default, self.dark, self.light),
            Ayu => ("Ayu", self.dark, self.light),
            Gruvbox => ("Gruvbox", self.dark, self.light),
            Nord => ("Nord", self.polar_night, self.snow_storm),
            Solarized => ("Solarized", self.dark, self.light),
            TokyoNight => ("Tokyo Night", self.night, self.day),
            Dracula => ("Dracula", self.dark, self.alucard),
            Catppuccin => ("Catppuccin", self.mocha, self.latte),
            One => ("One", self.dark, self.light),
            Everforest => ("Everforest", self.dark, self.light),
            RosePine => ("Rosé Pine", self.main, self.dawn),
            Kanagawa => ("Kanagawa", self.wave, self.lotus),
            Custom => (self.custom, self.dark, self.light),
        };
        (
            name,
            match appearance {
                ThemeAppearance::Dark => dark,
                ThemeAppearance::Light => light,
            },
        )
    }

    pub fn launch_labels(&self) -> [&'static str; 10] {
        [
            self.launch_id,
            self.executable,
            self.arguments,
            self.work_dir,
            self.description,
            self.kind,
            self.os_list,
            self.arch,
            self.beta_key,
            self.owns_dlc,
        ]
    }

    pub fn dlc_option_label(&self, dlc: &AppDlcInfo) -> String {
        match dlc.display_name() {
            Some(name) if !name.is_empty() => format!("{name} ({})", dlc.appid),
            _ => format!("{} {}", self.app, dlc.appid),
        }
    }

    pub fn launch_presets(
        &self,
        field: usize,
    ) -> impl ExactSizeIterator<Item = (&'static str, &'static str)> + use<> {
        const fn platform(index: usize) -> (&'static str, &'static str, &'static str) {
            let (value, label) = OS_OPTIONS[index];
            (value, label, label)
        }

        // The first column is the literal Steam value.
        let choices: &'static [(&str, &str, &str)] = match field {
            5 => &[
                ("default", "Default", "默认"),
                ("option1", "Option 1", "选项 1"),
                ("option2", "Option 2", "选项 2"),
                ("option3", "Option 3", "选项 3"),
                ("config", "Configuration", "配置"),
                ("editor", "Editor", "编辑器"),
                ("manual", "Manual", "手册"),
                ("server", "Server", "服务器"),
                ("vr", "VR", "VR"),
                ("openxr", "OpenXR", "OpenXR"),
                ("openvr", "OpenVR", "OpenVR"),
                ("othervr", "Other VR", "其他 VR"),
                ("none", "None", "无"),
                ("", "Clear (empty)", "清空"),
            ],
            OS_LIST => {
                const {
                    &[
                        platform(0),
                        platform(1),
                        platform(2),
                        ("", "Clear (all platforms)", "清空（全部平台）"),
                    ]
                }
            }
            7 => &[
                ("64", "64-bit", "64 位"),
                ("32", "32-bit", "32 位"),
                ("", "Clear (any)", "清空（不限）"),
            ],
            _ => &[],
        };
        let zh = self.zh();
        choices
            .iter()
            .map(move |&(value, en, cn)| (value, if zh { cn } else { en }))
    }

    pub fn app_count(&self, n: usize) -> String {
        if self.zh() {
            format!("{n} 个应用")
        } else {
            format!("{n} {}", if n == 1 { "app" } else { "apps" })
        }
    }

    pub fn shard_count(&self, n: usize) -> String {
        if self.zh() {
            format!("{n} 个分片")
        } else {
            format!("{n} {}", if n == 1 { "shard" } else { "shards" })
        }
    }

    pub fn artwork_count(&self, n: usize) -> String {
        if self.zh() {
            format!("{n} 个图片槽位")
        } else {
            format!("{n} artwork {}", if n == 1 { "slot" } else { "slots" })
        }
    }

    pub fn slot(&self, slot: smf_core::ArtworkSlot) -> &'static str {
        use smf_core::ArtworkSlot::*;
        match slot {
            Icon => self.icon,
            Header => self.header,
            Hero => self.hero,
            Logo => self.logo,
            Capsule => self.capsule,
        }
    }

    pub fn restore_prompt(&self, destination: &str) -> String {
        if self.zh() {
            format!("还原到 {destination}？此备份之后的更改将丢失。")
        } else {
            format!("Restore to {destination}? Changes since this backup will be lost.")
        }
    }

    pub fn raw_hint_for(&self, kind: &str) -> String {
        if self.zh() {
            format!("{kind} 以文本显示。请输入新值进行替换。")
        } else {
            format!("{kind} is shown as text. Enter a new value to replace it.")
        }
    }

    pub fn profile_prompt(&self, action: &crate::workflow::ProfileAction) -> String {
        use crate::workflow::ProfileAction::*;
        match action {
            Create => self.create_profile.into(),
            Import => self.import_profile.into(),
            Delete(id) if self.zh() => format!("删除配置“{id}”及其所有已保存的补丁？"),
            Delete(id) => format!("Delete profile “{id}” and all its saved patches?"),
            Switch(id) if self.zh() => format!("切换到配置“{id}”"),
            Switch(id) => format!("Switch to profile “{id}”"),
            Clone(id) | Rename(id) | Export(id) => {
                let verb = action.title(self);
                if self.zh() {
                    format!("{verb}配置“{id}”")
                } else {
                    format!("{verb} profile “{id}”")
                }
            }
        }
    }

    pub fn preserved(&self, count: usize) -> String {
        if self.zh() {
            format!("保留 {count} 个其他字段")
        } else {
            format!("{count} extra fields preserved")
        }
    }

    pub fn apply_label(&self, n: usize) -> String {
        if self.zh() {
            format!("{}  ·  {n} 项待应用", self.apply)
        } else {
            format!("{}  ·  {n} pending", self.apply)
        }
    }

    pub fn apply_tooltip(&self, mut hint: String, unchanged: usize, skipped: usize) -> String {
        if unchanged > 0 {
            let label = if self.zh() {
                "个已生效"
            } else {
                "already applied"
            };
            hint.push_str(&format!("  ·  {unchanged} {label}"));
        }
        if skipped > 0 {
            let label = if self.zh() { "个已跳过" } else { "skipped" };
            hint.push_str(&format!("  ·  {skipped} {label}"));
        }
        hint
    }

    pub fn warning_running(&self, count: usize) -> String {
        if self.zh() {
            format!("Steam 正在运行（{count} 个进程）。请先退出 Steam，以免丢失更改。")
        } else {
            format!(
                "Steam is running ({count} processes). Exit Steam first to avoid losing changes."
            )
        }
    }
}

strings! {
    profile: "Profile", "配置";
    no_profile: "No profile loaded", "尚未加载配置";
    select_install: "Select a Steam installation", "选择 Steam 安装目录";
    native: "Native", "原生安装";
    mac_default: "macOS Default", "macOS 默认安装";
    win_registry: "Windows (Registry)", "Windows（注册表）";
    win_default: "Windows Default", "Windows 默认安装";
    reload: "Reload", "重新加载";
    reload_hint: "Rescan appinfo, libraries and Steam processes", "重新扫描应用缓存、游戏库和 Steam 进程";
    stopped: "Steam Stopped", "Steam 已停止";
    running: "Steam Running", "Steam 运行中";
    apply: "Apply", "应用";
    backups: "Backups", "备份";
    settings: "Settings", "设置";
    search: "Search library", "搜索游戏库";
    search_hint: "Search name, AppID or publisher", "搜索名称、应用 ID 或发行商";
    all: "All", "全部";
    installed: "Installed", "已安装";
    not_installed: "Not Installed", "未安装";
    modified: "Modified", "已修改";
    show_hidden: "Show hidden", "显示隐藏项";
    showing_hidden: "Showing hidden items", "已显示隐藏项";
    show_hidden_hint: "Include DLC, unnamed entries, configs and apps without a launch command.", "显示 DLC、未命名条目、配置和没有启动项的应用。";
    hide_hidden_hint: "Show only launchable apps.", "仅显示可启动的应用。";
    library: "LIBRARY", "游戏库";
    apps: "apps", "个应用";
    app: "App", "应用";
    app_id: "AppID", "应用 ID";
    unknown: "Unknown", "未知";
    enabled: "Enabled", "已启用";
    disabled: "Disabled", "已停用";
    none: "None", "无";
    patch: "Patch", "补丁";
    overview: "Overview", "概览";
    metadata: "Metadata", "元数据";
    launch_menu: "Launch Menu", "启动菜单";
    raw_vdf: "Raw VDF", "原始 VDF";
    pending_diff: "Pending Diff", "待应用更改";
    scanning: "Scanning Steam library…", "正在扫描 Steam 游戏库…";
    switching: "Switching profile…", "正在切换配置…";
    reading: "Reading local data", "正在读取本地数据";
    previous_library: "Showing the previous library.", "当前显示上次加载的游戏库。";
    cannot_open: "Could not open this app", "无法打开此应用";
    loading_app: "Loading app…", "正在加载应用…";
    no_steam: "No Steam installation detected", "未检测到 Steam 安装";
    no_library: "Steam library unavailable", "无法访问 Steam 游戏库";
    no_library_hint: "Set the Steam root in Settings, reload or use --appinfo <PATH> to open a v40–v42 cache.", "在设置中指定 Steam 根目录，重新加载或使用 --appinfo <路径> 打开 v40–v42 缓存。";
    empty_library: "This library is empty", "游戏库为空";
    empty_hint: "Reload after Steam has populated the appinfo cache.", "等待 Steam 生成应用缓存后重新加载。";
    no_match: "No apps match", "没有匹配的应用";
    filter_hint: "Try another search or clear a filter.", "尝试其他关键词或清除筛选条件。";
    choose_app: "Choose an app", "选择应用";
    choose_hint: "Select a title from the library to see its metadata.", "从游戏库中选择应用以查看元数据。";

    name: "Name", "名称";
    sort_as: "Sort As", "排序名称";
    developer: "Developer", "开发商";
    publisher: "Publisher", "发行商";
    os: "OS", "操作系统";
    controller: "Controller Support", "控制器支持";
    release_state: "Release State", "发行状态";
    release_date: "Release Date", "发行日期";
    install_dir: "Install Directory", "安装目录";
    library_folder: "Library Folder", "库文件夹";
    steam_release: "Steam Release", "Steam 发行日期";
    original_release: "Original Release", "最初发行日期";
    details: "App details", "应用详情";
    localized_names: "Localized names", "本地化名称";
    company_scope: "Local VDF only · Steam Game Details fetches online", "仅本地 VDF · Steam 在线游戏信息由商店接口拉取";
    localized_hint: "Steam uses the matching localized name for your client language before falling back to Name.", "Steam 客户端会优先显示对应语言的本地化名称。中文 Steam 下改名请同时修改或移除 schinese。";
    language_code: "Language", "语言代码";
    localized_name: "Localized Name", "本地化名称";
    add: "Add", "添加";
    remove: "Remove", "移除";
    removed: "Removed", "已移除";
    invalid_language: "Enter a language code using only ASCII letters, digits, underscores or hyphens.", "语言代码不能为空，只能包含英文字母、数字、下划线或连字符。";
    duplicate_language: "This language already has a name. Edit the existing row.", "该语言已有名称，请编辑已有条目。";
    no_names: "No localized names in this cache.", "此缓存中没有本地化名称。";
    icon: "Icon", "图标";
    icon_scope: "Overwrites Steam's local librarycache icon (affects all accounts). Steam may replace it after a cache refresh or game update; re-apply your profile or restore from Backups.", "覆写 Steam 本地 librarycache 图标缓存（对所有账号生效）。Steam 刷新缓存或游戏更新时可能被覆盖，重新应用 Profile 即可恢复，也可通过备份还原原图标。";
    no_icon_hash: "This app has no Steam icon hash in appinfo", "该应用在 appinfo 中没有 Steam 图标哈希";
    icon_cache: "librarycache", "图标缓存 (librarycache)";
    header: "Header", "页眉图";
    hero: "Hero", "背景图";
    logo: "Logo", "标志";
    capsule: "Capsule", "封面图";
    artwork: "Artwork", "封面图";
    steam_account: "Steam account", "Steam 账号";
    no_account: "Icons work without an account. Other artwork requires a Steam account.", "未检测到 Steam 账号。图标可以应用，其他图片需要账号。";
    account_auto: "Auto (Most Recent)", "自动（最近使用）";
    most_recent: "Most recent", "最近使用";
    account_hint: "Choose the account whose custom artwork you want to preview and update.", "选择要预览和更新自定义图片的 Steam 账号。";
    modify: "Modify", "修改";
    clear_artwork: "Clear", "清除";
    clear_artwork_hint: "Remove custom artwork from Steam when you apply changes", "应用更改时移除 Steam 自定义图片，恢复官方图";
    revert_artwork_hint: "Remove this artwork override from the profile", "从配置中移除此图片的更改";
    choose_image: "Choose image", "选择图片";
    saving_artwork: "Saving artwork…", "正在保存图片…";
    pending_custom: "Pending custom", "待应用新图";
    pending_clear: "Pending clear", "待恢复官方图";
    custom_artwork: "Custom", "已自定义";
    official: "Official", "官方图";
    grid_target: "Grid file", "目标图片文件";
    replaces: "Replaces", "替换原图";
    set_artwork: "Set", "设置";
    missing: "Missing", "缺失";
    review: "Review & Apply All…", "检查并应用全部更改…";
    no_changes: "No pending changes", "没有待应用的更改";
    same_cache: "The effective values match the local Steam cache.", "当前值与本地 Steam 缓存一致。";
    root: "Root", "根节点";
    absent: "(absent)", "（不存在）";
    reset_app: "Reset App Changes", "重置应用更改";
    reset_app_hint: "Remove this app’s patch and note from the active profile", "从当前配置中移除此应用的补丁和备注";
    save_profile: "Save to Profile", "保存至配置";
    discard: "Discard Draft", "舍弃草稿";
    toggle_patch: "Toggle this app’s patch in the active profile", "在当前配置中启用或停用此应用的补丁";
    field: "Field", "字段";
    steam_value: "Steam value", "Steam 原值";
    profile_value: "Profile value", "配置值";
    revert: "Revert", "还原";
    revert_hint: "Restore the Steam value and remove this field’s operation", "恢复 Steam 原值并移除此字段的操作";
    patch_note: "Patch Note", "补丁备注";
    disabled_hint: "Editing a disabled patch. Enable it to include these values in the diff.", "正在编辑已停用的补丁。启用后才会在差异中显示这些值。";
    unix_hint: "Unix seconds (Int32)", "Unix 时间戳（秒，Int32）";
    note_hint: "Optional note for this profile", "当前配置的备注（可选）";
    saved_profile: "Saved to profile.", "已保存至配置。";
    unchanged_profile: "No profile changes.", "配置未更改。";

    id_required: "ID *", "启动 ID *";
    executable_required: "Executable *", "可执行文件 *";
    executable: "Executable", "可执行文件";
    arguments: "Arguments", "参数";
    work_dir: "Working Directory", "工作目录";
    description: "Description", "描述";
    kind: "Type", "类型";
    os_list: "OS List", "操作系统";
    all_platforms: "All platforms", "全部平台";
    arch: "OS Arch", "系统架构";
    beta_key: "BetaKey", "测试版密钥";
    owns_dlc: "Owns DLC", "已拥有 DLC";
    no_dlc_required: "No DLC required", "无需 DLC";
    select_dlcs: "Select DLCs for this app", "选择此应用的 DLC";
    no_dlcs_found: "No DLCs found for this app", "未找到此应用的 DLC";
    clear_dlcs: "Clear (no DLC required)", "清空（无需 DLC）";
    save_entry: "Save Entry", "保存启动项";
    cancel: "Cancel", "取消";
    extra_fields: "Extra fields", "其他字段";
    retained: "preserved", "已保留";
    add_launch: "+ Add Launch Entry", "+ 添加启动项";
    revert_launch: "Revert Launch Menu", "还原启动菜单";
    new_launch: "New launch entry", "新建启动项";
    no_launch: "This app has no launch entries.", "此应用没有启动项。";
    current_platform_only: "Current platform only", "仅显示当前平台";
    no_platform_launch: "No launch entries match the current platform.", "没有匹配当前平台的启动项。";
    choose_preset: "Choose preset", "选择默认选项";
    browse_executable: "Browse executable", "选择可执行文件";
    browse_work_dir: "Browse working directory", "选择工作目录";
    browse_directory_error: "Could not open the directory picker.", "无法打开目录选择器。";
    move_up: "Move up", "上移";
    move_down: "Move down", "下移";
    cannot_move: "Cannot move this entry.", "无法移动此启动项。";
    launch_id: "Launch ID", "启动 ID";
    collapse: "Collapse", "收起";
    edit: "Edit", "编辑";
    delete: "Delete", "删除";
    invalid_raw_key: "This duplicate or slash-containing key cannot be addressed by a patch path.", "此键重复或包含斜杠，无法通过补丁路径定位。";
    path: "Path", "路径";
    value: "Value", "值";
    set_field: "Set Field", "设置字段";
    remove_field: "Remove Field", "移除字段";

    apply_changes: "Apply Changes", "应用更改";
    backups_restore: "Backups & Restore", "备份与还原";
    manage_profiles: "Manage Profiles", "管理配置";
    close: "Close (Escape)", "关闭（Esc）";
    planning: "Planning changes…", "正在生成更改计划…";
    applying: "Applying reviewed patches…", "正在应用已确认的补丁…";
    applied: "Patches applied", "已应用补丁";
    applied_apps: "Applied apps", "已应用的应用";
    backup_id: "Backup ID", "备份 ID";
    no_backup_created: "No backup created", "未创建备份";
    skipped: "Skipped missing apps", "已跳过的缺失应用";
    unchanged: "Unchanged apps", "未更改的应用";
    automatic_backup: "Create automatic backup", "自动创建备份";
    compact_strings: "Compact string tables", "压缩字符串表";
    nothing_to_apply: "No changes to apply.", "没有可应用的更改。";
    apply_note: "Only saved, enabled patches will be written to Steam.", "仅将已保存且已启用的补丁写入 Steam。";
    apply_patches: "Apply Patches", "应用补丁";
    changed_file: "Changed file", "已更改的文件";
    changed_shards: "Changed shards", "已更改的分片";
    restored: "Restored", "已还原";
    restored_shards: "Restored shards", "已还原的分片";
    reading_backups: "Reading backup manifests…", "正在读取备份清单…";
    restoring: "Verifying and restoring backup…", "正在验证并还原备份…";
    backup_restored: "Backup restored", "已还原备份";
    affected: "Affected apps", "受影响的应用";
    no_backups: "No backups yet. Enable automatic backup when applying changes.", "暂无备份。应用更改时可启用自动备份。";
    requires: "Requires", "需要";
    restore: "Restore", "还原";
    source: "Source", "来源";
    confirm_restore: "Confirm Restore", "确认还原";
    force_apply: "Force apply while Steam is running", "在 Steam 运行时强制应用";
    force_restore: "Force restore while Steam is running", "在 Steam 运行时强制还原";
    profile_id: "Profile ID", "配置 ID";
    optional_name: "Optional display name", "显示名称（可选）";
    active_changed: "Active profile changed.", "已切换当前配置。";
    created: "Profile created.", "已创建配置。";
    cloned: "Profile cloned.", "已复制配置。";
    renamed: "Profile renamed.", "已重命名配置。";
    deleted: "Profile deleted.", "已删除配置。";
    imported: "Profile imported.", "已导入配置。";
    exported: "Profile exported.", "已导出配置。";
    updating: "Updating profiles…", "正在更新配置…";
    create_profile: "Create profile", "创建配置";
    import_profile: "Import profile", "导入配置";
    display_name: "Display Name", "显示名称";
    profile_path: "Profile file path", "配置文件路径";
    profile_file_hint: "profile.smf.zip or profile.json", "profile.smf.zip 或 profile.json";
    browse: "Browse", "浏览";
    browse_error: "Could not open the file picker.", "无法打开文件选择器。";
    path_encoding: "Choose a path that can be displayed as text.", "请选择可显示为文本的文件路径。";
    bundle_hint: "Profiles with custom images require .smf.zip. VDF-only profiles support .json and .smf.zip. Import detects either format automatically.", "含自定义图片的配置请导出为 .smf.zip。仅含 VDF 的配置可导出为 .json 或 .smf.zip。导入时会自动识别这两种格式。";
    bundle_required: "Choose .smf.zip to include this profile’s custom images.", "此配置含自定义图片，请导出为 .smf.zip。";
    overwrite: "Overwrite existing", "覆盖已有配置";
    active: "Active", "当前使用";
    switch: "Switch", "切换";
    clone_profile: "Clone", "复制";
    rename: "Rename", "重命名";
    export: "Export", "导出";
    create: "Create", "创建";
    import: "Import", "导入";
    confirm_delete: "Confirm Delete", "确认删除";

    general: "General & Language", "常规与语言";
    interface_language: "Interface Language", "界面语言";
    languages: "Steam Metadata Languages", "Steam 元数据偏好语言";
    languages_hint: "List Steam language codes in order of preference, separated by commas.", "按偏好顺序填写 Steam 语言代码，用逗号分隔。";
    language_default: "Use Language Default", "使用当前语言默认值";
    steam_root: "Steam Root Override", "自定义 Steam 根目录";
    root_hint: "Optional. Leave blank to detect Steam automatically.", "可选。留空时自动检测 Steam。";
    cli_hint: "The --appinfo path takes priority for this session.", "本次启动优先使用 --appinfo 指定的路径。";
    clear: "Clear", "清空";
    appearance: "Appearance & Custom Colors", "外观与自定义配色";
    appearance_mode: "Appearance Mode", "外观模式";
    dark: "Dark", "深色";
    light: "Light", "浅色";
    switch_to_light: "Switch to light mode", "切换到浅色模式";
    switch_to_dark: "Switch to dark mode", "切换到深色模式";
    preset: "Theme Preset", "主题预设";
    steam_default: "Steam Default", "Steam 默认";
    polar_night: "Polar Night", "极夜";
    snow_storm: "Snow Storm", "暴雪";
    night: "Night", "夜晚";
    day: "Day", "白昼";
    alucard: "Alucard", "阿鲁卡多";
    mocha: "Mocha", "摩卡";
    latte: "Latte", "拿铁";
    main: "Main", "经典";
    dawn: "Dawn", "黎明";
    wave: "Wave", "海浪";
    lotus: "Lotus", "莲花";
    custom: "Custom", "自定义";
    copy_preset: "Copy preset to Custom", "将当前预设复制到自定义";
    custom_colors: "Custom Colors", "自定义配色";
    color_hint: "Enter #RRGGBB to preview a custom color. Blank fields use Steam defaults.", "输入 #RRGGBB 实时预览自定义颜色。留空使用 Steam 默认值。";
    top_bar: "Top Bar", "顶栏";
    sidebar: "Sidebar", "侧栏";
    content: "Content", "主区域";
    card: "Card", "卡片";
    accent: "Accent", "强调色";
    primary_text: "Primary Text", "主要文字";
    secondary_text: "Secondary Text", "次要文字";
    border: "Border", "边框";
    success: "Success", "成功";
    warning: "Warning", "警告";
    danger: "Danger", "危险";
    reset: "Reset", "重置";
    reset_theme: "Reset to Steam Default", "恢复 Steam 默认配色";
    shortcuts: "Keyboard Shortcuts", "快捷键";
    shortcut_hint: "Click a shortcut, then press the new keys. Press Esc to cancel. Changes take effect on save.", "点击快捷键后按下新的按键组合，按 Esc 取消。保存后生效。";
    record_shortcut: "Click to record shortcut", "点击后按下键盘修改快捷键";
    recording_shortcut: "Press keys… (Esc to cancel)", "请按下快捷键…（Esc 取消）";
    unsupported_shortcut: "Unsupported shortcut. Try another key or combination.", "不支持此快捷键，请尝试其他按键或组合。";
    shortcut_conflict: "Conflict", "冲突";
    reset_shortcuts: "Reset All Shortcuts", "重置全部快捷键";
    invalid_color: "Use #RRGGBB for custom colors.", "请使用 #RRGGBB 格式填写自定义颜色。";
    invalid_shortcut: "Invalid shortcut", "快捷键格式无效";
    conflict: "Shortcut conflict", "快捷键冲突";
    invalid_languages: "Check the comma-separated Steam language codes.", "请检查用逗号分隔的 Steam 语言代码。";
    save_settings: "Save Settings", "保存设置";
    settings_saved: "Settings saved.", "设置已保存。";
    save_failed: "Could not save settings.", "无法保存设置。";
    focus_hint: "Focus the library search box", "聚焦游戏库搜索框";
    save_draft: "Save Draft", "保存草稿";
    save_hint: "Save metadata, a launch entry or settings", "保存元数据、启动项或设置";
    apply_hint: "Review all enabled patches", "检查所有已启用的补丁";
    backup_hint: "Browse and restore backups", "浏览和还原备份";
    profile_hint: "Manage saved patch profiles", "管理已保存的补丁配置";
    settings_hint: "Change language, appearance and shortcuts", "更改语言、外观和快捷键";
    prev_app: "Previous App", "上一个应用";
    next_app: "Next App", "下一个应用";
    previous_hint: "Select the previous result in the library", "选择游戏库中的上一个搜索结果";
    next_hint: "Select the next result in the library", "选择游戏库中的下一个搜索结果";
    overview_hint: "View details and artwork", "查看详情和图片";
    metadata_hint: "Edit application metadata", "编辑应用元数据";
    launch_hint: "Edit launch entries", "编辑启动项";
    raw_hint: "Inspect and edit VDF fields", "查看和编辑 VDF 字段";
    diff_hint: "Compare pending changes", "对比待应用的更改";
    loading_wait: "Wait for the library to finish loading.", "请等待游戏库加载完成。";
    profile_changed: "Profile changed on disk. Reload before saving.", "磁盘上的配置已更改，请重新加载后再保存。";
    profile_save_error: "Could not save profile", "无法保存配置";
    stale_diff: "The profile or Steam data changed. Reload and review the new diff.", "配置或 Steam 数据已更改，请重新加载并检查最新差异。";
    file_required: "Enter a profile file path.", "请填写配置文件路径。";
    export_vdf_error: "Choose .json or .smf.zip for export. Steam VDF files cannot be export targets.", "请选择 .json 或 .smf.zip 作为导出目标，不能导出到 Steam VDF 文件。";
    launch_required: "ID and Executable are required.", "请填写启动 ID 和可执行文件。";
    launch_nul: "Launch fields cannot contain NUL.", "启动项字段不能包含空字符。";
    launch_gone: "Launch entry no longer exists.", "此启动项已不存在。";
    path_invalid: "Use a slash-separated path without blank segments or NUL.", "请用斜杠分隔路径，路径中不能有空白段或空字符。";
    string_nul: "Strings cannot contain NUL.", "字符串不能包含空字符。";
    float_invalid: "Enter a finite Float32 value.", "请填写有限的 Float32 数值。";
    parent_app: "Parent AppID", "父应用 ID";
    cache_missing: "No longer in the cache. Reload the library.", "缓存中已无此应用，请重新加载游戏库。";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::OWNS_DLC;
    use crate::workflow::ProfileAction;

    #[test]
    fn shortcut_recording_explains_capture_cancel_and_errors_in_both_languages() {
        for (s, click, cancel, unsupported, conflict) in [
            (&EN, "Click", "Esc to cancel", "Unsupported", "Conflict"),
            (&ZH, "点击", "Esc 取消", "不支持", "冲突"),
        ] {
            assert!(s.shortcut_hint.contains(click) && s.shortcut_hint.contains(cancel));
            assert!(s.record_shortcut.contains(click));
            assert!(s.recording_shortcut.contains(cancel));
            assert!(s.unsupported_shortcut.contains(unsupported));
            assert_eq!(s.shortcut_conflict, conflict);
        }
    }

    #[test]
    fn dlc_picker_localizes_labels_hints_and_unnamed_apps() {
        let mut dlc = AppDlcInfo {
            appid: 87,
            name: None,
            localized_name: None,
        };
        assert_eq!(EN.dlc_option_label(&dlc), "App 87");
        assert_eq!(ZH.dlc_option_label(&dlc), "应用 87");
        dlc.name = Some("Expansion".into());
        assert_eq!(EN.dlc_option_label(&dlc), "Expansion (87)");
        dlc.localized_name = Some("扩展包".into());
        assert_eq!(ZH.dlc_option_label(&dlc), "扩展包 (87)");
        assert_eq!(EN.launch_labels()[OWNS_DLC], "Owns DLC");
        assert_eq!(ZH.launch_labels()[OWNS_DLC], "已拥有 DLC");
        assert_eq!(EN.no_dlc_required, "No DLC required");
        assert_eq!(ZH.no_dlc_required, "无需 DLC");
        assert_eq!(EN.select_dlcs, "Select DLCs for this app");
        assert_eq!(ZH.select_dlcs, "选择此应用的 DLC");
        assert_eq!(EN.no_dlcs_found, "No DLCs found for this app");
        assert_eq!(ZH.no_dlcs_found, "未找到此应用的 DLC");
        assert_eq!(EN.clear_dlcs, "Clear (no DLC required)");
        assert_eq!(ZH.clear_dlcs, "清空（无需 DLC）");
    }

    #[test]
    fn launch_presets_keep_steam_values_and_localize_the_clear_actions() {
        for (field, count, clear_en, clear_zh) in [
            (5, 14, "Clear (empty)", "清空"),
            (OS_LIST, 4, "Clear (all platforms)", "清空（全部平台）"),
            (7, 3, "Clear (any)", "清空（不限）"),
        ] {
            let mut values = std::collections::HashSet::new();
            for ((value, en), (zh_value, zh)) in
                EN.launch_presets(field).zip(ZH.launch_presets(field))
            {
                assert_eq!(value, zh_value);
                assert!(values.insert(value));
                assert!(!en.trim().is_empty() && !zh.trim().is_empty());
                if value.is_empty() {
                    assert_eq!((en, zh), (clear_en, clear_zh));
                }
            }
            assert_eq!(values.len(), count);
            assert!(values.contains(""));
        }
        assert_eq!(EN.launch_presets(5).next(), Some(("default", "Default")));
        assert_eq!(ZH.launch_presets(5).next(), Some(("default", "默认")));
        for s in [&EN, &ZH] {
            assert!(s.launch_presets(OS_LIST).take(3).eq(OS_OPTIONS));
            assert!(
                s.launch_presets(OS_LIST)
                    .all(|(value, _)| !value.contains(','))
            );
        }
        assert_eq!(ZH.launch_presets(7).next(), Some(("64", "64 位")));
    }

    #[test]
    fn preset_cards_show_localized_variants_for_each_appearance() {
        for preset in ThemePreset::ALL {
            let (name, dark) = EN.preset_labels(preset, ThemeAppearance::Dark);
            let (light_name, light) = EN.preset_labels(preset, ThemeAppearance::Light);
            assert_eq!(name, light_name);
            assert_ne!(dark, light);
            let (_, zh_dark) = ZH.preset_labels(preset, ThemeAppearance::Dark);
            let (_, zh_light) = ZH.preset_labels(preset, ThemeAppearance::Light);
            assert_ne!(zh_dark, zh_light);
            assert_ne!(zh_dark, dark);
            assert_ne!(zh_light, light);
        }
    }

    #[test]
    fn metadata_hints_explain_local_and_online_sources_in_both_languages() {
        for (s, local, online) in [(&EN, "Local VDF", "online"), (&ZH, "本地 VDF", "在线")] {
            assert!(s.company_scope.contains(local));
            assert!(s.company_scope.contains(online));
        }
        assert!(EN.localized_hint.contains("client language"));
        assert!(ZH.localized_hint.contains("schinese"));
    }

    #[test]
    fn apply_label_counts_pending_apps_and_tooltip_preserves_the_shortcut() {
        for (s, label, applied, skipped) in [
            (&EN, "Apply  ·  1 pending", "2 already applied", "3 skipped"),
            (&ZH, "应用  ·  1 项待应用", "2 个已生效", "3 个已跳过"),
        ] {
            assert_eq!(s.apply_label(1), label);
            let hint = format!("{}  ·  Ctrl+Shift+A", s.apply_hint);
            assert_eq!(s.apply_tooltip(hint.clone(), 0, 0), hint);
            assert_eq!(
                s.apply_tooltip(hint.clone(), 2, 0),
                format!("{hint}  ·  {applied}")
            );
            assert_eq!(
                s.apply_tooltip(hint.clone(), 0, 3),
                format!("{hint}  ·  {skipped}")
            );
            assert_eq!(
                s.apply_tooltip(hint.clone(), 2, 3),
                format!("{hint}  ·  {applied}  ·  {skipped}")
            );
        }
    }

    #[test]
    fn dynamic_labels_preserve_data_and_use_the_active_language() {
        let en = tr(UiLanguage::En);
        let zh = tr(UiLanguage::ZhCn);
        assert_eq!(
            en.installation(SteamInstallKind::WindowsRegistry),
            "Windows (Registry)"
        );
        assert_eq!(
            zh.installation(SteamInstallKind::WindowsRegistry),
            "Windows（注册表）"
        );
        assert_eq!(en.app_count(1), "1 app");
        assert_eq!(en.app_count(2), "2 apps");
        assert_eq!(zh.app_count(2), "2 个应用");
        assert_eq!(zh.error(&CoreError::SteamNotFound), zh.no_steam);
        let action = ProfileAction::Rename("demo".into());
        for (a, b, value) in [
            (
                en.restore_prompt("/fixture"),
                zh.restore_prompt("/fixture"),
                "/fixture",
            ),
            (
                en.profile_prompt(&action),
                zh.profile_prompt(&action),
                "demo",
            ),
            (en.warning_running(3), zh.warning_running(3), "3"),
            (en.apply_label(11), zh.apply_label(11), "11"),
            (en.raw_hint_for("Int32"), zh.raw_hint_for("Int32"), "Int32"),
        ] {
            assert_ne!(a, b);
            assert!(a.contains(value) && b.contains(value));
        }
    }
}
