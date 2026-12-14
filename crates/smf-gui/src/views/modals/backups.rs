use gpui_kit::{
    component::{Disableable, button::ButtonVariants, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{BackupManifest, RestoreReport};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    format::{
        app_ids, artwork_only, backup_badge, backup_compatible, backup_summary, restored_files,
        version_label,
    },
    views::forms::button,
    workflow::can_write,
};

#[derive(Default)]
pub(super) struct Backups {
    entries: Vec<BackupManifest>,
    confirming: Option<String>,
    report: Option<RestoreReport>,
}

fn local_time(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|s| jiff::Timestamp::from_second(s).ok())
        .map(|timestamp| {
            timestamp
                .to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S %Z")
                .to_string()
        })
        .unwrap_or_else(|| format!("Unix {seconds}"))
}

impl LibraryBrowser {
    pub(in crate::views) fn open_backups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = &self.state.library else {
            return;
        };
        if self.state.loading.is_some() || self.modal.is_some() {
            return;
        }
        let workspace = library.workspace.clone();
        self.show_modal(Panel::Backups(Backups::default()), window, cx);
        let s = self.strings;
        self.modal_job(
            self.strings.reading_backups,
            false,
            move || workspace.list_backups().map_err(|e| s.error(&e)),
            |view, entries, _| {
                if let Some(Panel::Backups(panel)) = view.modal.as_mut().map(|m| &mut m.panel) {
                    panel.entries = entries;
                }
            },
            cx,
        );
    }

    fn confirm_backup(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if let Some(Modal {
            panel: Panel::Backups(panel),
            error,
            ..
        }) = &mut self.modal
        {
            panel.confirming = id;
            *error = None;
            cx.notify();
        }
    }

    fn restore_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(library) = &self.state.library else {
            return;
        };
        let Some(Modal {
            panel: Panel::Backups(panel),
            force,
            ..
        }) = &self.modal
        else {
            return;
        };
        let Some(id) = panel.confirming.clone() else {
            return;
        };
        if !can_write(&self.state.steam_pids, *force) {
            return;
        }
        let workspace = library.workspace.clone();
        let force = *force && !self.state.steam_pids.is_empty();
        let s = self.strings;
        self.modal_job(
            self.strings.restoring,
            true,
            move || {
                workspace
                    .restore_backup(&id, force)
                    .map_err(|e| s.error(&e))
            },
            |view, report, cx| {
                if let Some(Panel::Backups(panel)) = view.modal.as_mut().map(|m| &mut m.panel) {
                    panel.report = Some(report);
                    panel.confirming = None;
                }
                view.reload(view.state.installation().cloned(), cx);
            },
            cx,
        );
    }

    pub(super) fn backup_panel(&self, modal: &Modal, panel: &Backups, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let body = v_flex().flex_1().min_h_0().gap(px(12.));
        if let Some(report) = &panel.report {
            return self.modal_scroll(
                modal,
                body.child(
                    div()
                        .text_size(px(18.))
                        .text_color(p.enabled)
                        .child(self.strings.backup_restored),
                )
                .child(format!(
                    "{}  ·  {}",
                    self.strings.backup_id, report.backup_id
                ))
                .child(restored_files(report, self.strings))
                .child(format!(
                    "{}  ·  {}",
                    self.strings.affected,
                    app_ids(&report.affected_apps, self.strings)
                )),
            );
        }
        if panel.entries.is_empty() {
            return body.when(modal.error.is_none(), |s| s.child(self.strings.no_backups));
        }
        let Some(installation) = self.state.installation() else {
            return body;
        };
        let list = v_flex()
            .gap(px(10.))
            .children(panel.entries.iter().enumerate().map(|(index, entry)| {
                let confirming = panel.confirming.as_ref() == Some(&entry.id);
                let version = entry.appinfo_version();
                let compatible = backup_compatible(entry, self.state.appinfo_version());
                let id = entry.id.clone();
                v_flex()
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .bg(p.card)
                    .p(px(14.))
                    .gap(px(6.))
                    .child(
                        h_flex()
                            .gap(px(12.))
                            .child(
                                div()
                                    .rounded(px(3.))
                                    .bg(p.blue.opacity(0.12))
                                    .text_color(p.blue)
                                    .px(px(6.))
                                    .py(px(2.))
                                    .text_size(px(12.))
                                    .child(backup_badge(entry, self.strings)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(entry.id.clone()),
                            )
                            .child(
                                div()
                                    .text_color(p.secondary)
                                    .child(local_time(entry.created_at_unix)),
                            )
                            .when(!compatible, |row| {
                                row.child(div().text_color(p.warning).child(format!(
                                    "{} {}",
                                    self.strings.requires,
                                    version_label(version)
                                )))
                            })
                            .when(compatible && !confirming, |row| {
                                row.child(
                                    button(("restore", index), self.strings.restore).on_click(
                                        cx.listener(move |view, _, _, cx| {
                                            view.confirm_backup(Some(id.clone()), cx)
                                        }),
                                    ),
                                )
                            }),
                    )
                    .child(format!(
                        "{}  ·  {} {}",
                        backup_summary(entry, self.strings),
                        self.strings.app,
                        app_ids(&entry.affected_apps, self.strings)
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.secondary)
                            .child(format!(
                                "{}  ·  {}",
                                self.strings.source,
                                backup_sources(entry)
                            )),
                    )
                    .when(confirming && compatible, |s| {
                        let mut paths = Vec::new();
                        if !artwork_only(entry) {
                            paths.push(installation.appinfo_path.display().to_string());
                        }
                        if let Some(art) = &entry.artwork {
                            if !art.icons.is_empty() {
                                paths.push(installation.librarycache_dir.display().to_string());
                            }
                            if let Some(id) = &art.account_id {
                                paths.push(
                                    installation
                                        .root
                                        .join("userdata")
                                        .join(id)
                                        .join("config")
                                        .join("grid")
                                        .display()
                                        .to_string(),
                                );
                            }
                        }
                        let destination = paths.join(" + ");
                        s.child(
                            div()
                                .text_color(p.warning)
                                .child(self.strings.restore_prompt(&destination)),
                        )
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .child(
                                    button("confirm-restore", self.strings.confirm_restore)
                                        .primary()
                                        .disabled(!can_write(&self.state.steam_pids, modal.force))
                                        .on_click(
                                            cx.listener(|view, _, _, cx| {
                                                view.restore_confirmed(cx)
                                            }),
                                        ),
                                )
                                .child(button("cancel-restore", self.strings.cancel).on_click(
                                    cx.listener(|view, _, _, cx| view.confirm_backup(None, cx)),
                                )),
                        )
                    })
            }));
        body.children(self.steam_warning(modal, self.strings.force_restore, cx))
            .child(self.modal_scroll(modal, list))
    }
}

fn backup_sources(backup: &BackupManifest) -> String {
    let mut paths = Vec::new();
    if !artwork_only(backup) {
        paths.push(backup.source_appinfo_dir.display().to_string());
    }
    if let Some(art) = &backup.artwork {
        if let Some(grid) = &art.grid_dir {
            paths.push(grid.display().to_string());
        }
        if !art.icons.is_empty() {
            let mut cache = backup.source_appinfo_dir.clone();
            if cache.ends_with("appinfo") {
                cache.pop();
            }
            if !cache.ends_with("appcache") {
                cache.push("appcache");
            }
            paths.push(cache.join("librarycache").display().to_string());
        }
    }
    paths.join(" + ")
}
