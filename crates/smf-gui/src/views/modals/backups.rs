use gpui_kit::{
    component::{Disableable, button::ButtonVariants, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{BackupManifest, RestoreReport};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    format::{app_ids, count, shard_names},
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
        if self.state.loading || self.modal.is_some() {
            return;
        }
        let workspace = library.workspace.clone();
        self.show_modal(Panel::Backups(Backups::default()), window, cx);
        self.modal_job(
            "Reading backup manifests…",
            false,
            move || workspace.list_backups().map_err(|e| e.to_string()),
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
        self.modal_job(
            "Verifying and restoring backup…",
            true,
            move || {
                workspace
                    .restore_backup(&id, force)
                    .map_err(|e| e.to_string())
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
                        .child("Backup restored"),
                )
                .child(format!("Backup ID  ·  {}", report.backup_id))
                .child(format!(
                    "Restored shards  ·  {}",
                    shard_names(&report.restored_shards)
                ))
                .child(format!(
                    "Affected apps  ·  {}",
                    app_ids(&report.affected_apps)
                )),
            );
        }
        if panel.entries.is_empty() {
            return body.when(modal.error.is_none(), |s| {
                s.child("No backups yet. Enable automatic backup when applying changes.")
            });
        }
        let destination = self
            .state
            .installation()
            .map(|item| item.appinfo_dir.display().to_string())
            .unwrap_or_default();
        let list = v_flex().gap(px(10.)).children(panel.entries.iter().enumerate().map(|(index, entry)| {
            let confirming = panel.confirming.as_ref() == Some(&entry.id);
            let id = entry.id.clone();
            v_flex().flex_shrink_0().rounded(px(6.)).bg(p.card).p(px(14.)).gap(px(6.))
                .child(h_flex().gap(px(12.))
                    .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(entry.id.clone()))
                    .child(div().text_color(p.secondary).child(local_time(entry.created_at_unix)))
                    .when(!confirming, |row| row.child(button(("restore", index), "Restore")
                        .on_click(cx.listener(move |view, _, _, cx| view.confirm_backup(Some(id.clone()), cx))))))
                .child(format!("{}  ·  Apps {}", count(entry.shards.len(), "shard"), app_ids(&entry.affected_apps)))
                .child(div().text_size(px(12.)).text_color(p.secondary).child(format!("Source  ·  {}", entry.source_appinfo_dir.display())))
                .when(confirming, |s| s
                    .child(div().text_color(p.warning).child(format!("Replace entire shards in {destination}? Changes since this backup will be lost.")))
                    .child(h_flex().gap(px(8.))
                        .child(button("confirm-restore", "Confirm Restore").primary()
                            .disabled(!can_write(&self.state.steam_pids, modal.force))
                            .on_click(cx.listener(|view, _, _, cx| view.restore_confirmed(cx))))
                        .child(button("cancel-restore", "Cancel")
                            .on_click(cx.listener(|view, _, _, cx| view.confirm_backup(None, cx))))))
        }));
        body.children(self.steam_warning(modal, "restore", cx))
            .child(self.modal_scroll(modal, list))
    }
}
