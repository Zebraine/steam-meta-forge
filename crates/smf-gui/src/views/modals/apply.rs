use std::sync::Arc;

use gpui_kit::{
    component::{Disableable, button::ButtonVariants, checkbox::Checkbox, h_flex, v_flex},
    *,
};
use smf_core::{ApplyOptions, ApplyPlan, ApplyReport};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    format::{app_ids, appinfo_filename, apply_summary, can_compact, changed_files},
    views::forms::button,
    workflow::{apply_reviewed, can_write},
};

#[derive(Default)]
pub(super) struct Apply {
    plan: Option<Arc<ApplyPlan>>,
    options: ApplyOptions,
    report: Option<ApplyReport>,
}

impl LibraryBrowser {
    pub(in crate::views) fn open_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = &self.state.library else {
            return;
        };
        if self.state.loading.is_some() || self.modal.is_some() {
            return;
        }
        let workspace = library.workspace.clone();
        let patches = library.profiles.patches.clone();
        self.show_modal(Panel::Apply(Apply::default()), window, cx);
        let s = self.strings;
        self.modal_job(
            self.strings.planning,
            false,
            move || workspace.plan_apply(&patches).map_err(|e| s.error(&e)),
            |view, plan, _| {
                if let Some(Panel::Apply(panel)) = view.modal.as_mut().map(|m| &mut m.panel) {
                    panel.plan = Some(Arc::new(plan));
                }
            },
            cx,
        );
    }

    fn apply_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(library) = &self.state.library else {
            return;
        };
        let Some(Modal {
            panel: Panel::Apply(panel),
            force,
            ..
        }) = &self.modal
        else {
            return;
        };
        let Some(plan) = panel.plan.clone() else {
            return;
        };
        if panel.report.is_some() || plan.is_empty() || !can_write(&self.state.steam_pids, *force) {
            return;
        }
        let workspace = library.workspace.clone();
        let patches = library.profiles.patches.clone();
        let options = ApplyOptions {
            force_while_steam_running: *force && !self.state.steam_pids.is_empty(),
            ..panel.options.clone()
        };
        let s = self.strings;
        self.modal_job(
            self.strings.applying,
            true,
            move || apply_reviewed(s, &workspace, &patches, &plan, &options),
            |view, report, cx| {
                if let Some(Panel::Apply(panel)) = view.modal.as_mut().map(|m| &mut m.panel) {
                    panel.report = Some(report);
                    panel.plan = None;
                }
                view.reload(view.state.installation().cloned(), cx);
            },
            cx,
        );
    }

    pub(super) fn apply_panel(&self, modal: &Modal, panel: &Apply, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let body = v_flex().flex_1().min_h_0().gap(px(12.));
        if let Some(report) = &panel.report {
            return self.modal_scroll(
                modal,
                body.child(
                    div()
                        .text_color(p.enabled)
                        .text_size(px(18.))
                        .child(self.strings.applied),
                )
                .child(format!(
                    "{}  ·  {}",
                    self.strings.applied_apps,
                    app_ids(&report.applied_apps, self.strings)
                ))
                .child(changed_files(report, self.strings))
                .child(format!(
                    "{}  ·  {}",
                    self.strings.backup_id,
                    report
                        .backup_id
                        .as_deref()
                        .unwrap_or(self.strings.no_backup_created)
                ))
                .child(format!(
                    "{}  ·  {}",
                    self.strings.skipped,
                    app_ids(&report.skipped_missing_apps, self.strings)
                ))
                .child(format!(
                    "{}  ·  {}",
                    self.strings.unchanged,
                    app_ids(&report.unchanged_apps, self.strings)
                )),
            );
        }
        let Some(plan) = &panel.plan else { return body };
        let profile = self
            .state
            .library
            .as_ref()
            .map(|l| l.profiles.active_profile_id.as_str())
            .unwrap_or_default();
        let summary = v_flex()
            .gap(px(5.))
            .child(
                div()
                    .text_color(p.blue)
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{}  ·  {} {profile}",
                        apply_summary(plan, self.strings),
                        self.strings.profile
                    )),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(p.secondary)
                    .child(format!(
                        "{}  ·  {}     {}  ·  {}",
                        self.strings.skipped,
                        app_ids(&plan.skipped_missing_apps, self.strings),
                        self.strings.unchanged,
                        app_ids(&plan.unchanged_apps, self.strings)
                    )),
            );
        let apps = plan
            .shards
            .values()
            .flat_map(|shard| &shard.apps)
            .chain(&plan.monolithic_apps);
        let changes = v_flex()
            .gap(px(10.))
            .child(summary)
            .children(apps.map(|app| {
                v_flex()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .mt(px(6.))
                            .text_color(p.blue)
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!(
                                "{}   /   {} {}",
                                appinfo_filename(app.shard),
                                self.strings.app_id,
                                app.appid
                            )),
                    )
                    .children(
                        app.changes
                            .iter()
                            .map(|change| self.change_card(change, cx)),
                    )
            }))
            .children(
                self.artwork_changes(&plan.artwork_changes, plan.artwork_account_id.as_deref()),
            );
        let option =
            |id: &'static str, label: &'static str, checked, set: fn(&mut ApplyOptions, bool)| {
                Checkbox::new(id)
                    .label(label)
                    .checked(checked)
                    .on_click(cx.listener(move |view, value: &bool, _, cx| {
                        if let Some(Panel::Apply(panel)) = view.modal.as_mut().map(|m| &mut m.panel)
                        {
                            set(&mut panel.options, *value);
                            cx.notify();
                        }
                    }))
            };
        body.child(self.modal_scroll(modal, changes))
            .children(self.steam_warning(modal, self.strings.force_apply, cx))
            .child(
                h_flex()
                    .gap(px(16.))
                    .flex_wrap()
                    .child(option(
                        "automatic",
                        self.strings.automatic_backup,
                        panel.options.create_backup,
                        |o, v| o.create_backup = v,
                    ))
                    .children(can_compact(plan).then(|| {
                        option(
                            "compact",
                            self.strings.compact_strings,
                            panel.options.compact_strings,
                            |o, v| o.compact_strings = v,
                        )
                    })),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(p.secondary)
                            .text_size(px(13.))
                            .child(if plan.is_empty() {
                                self.strings.nothing_to_apply
                            } else {
                                self.strings.apply_note
                            }),
                    )
                    .child(
                        button("apply-patches", self.strings.apply_patches)
                            .primary()
                            .disabled(
                                plan.is_empty() || !can_write(&self.state.steam_pids, modal.force),
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.apply_confirmed(cx))),
                    ),
            )
    }
}
