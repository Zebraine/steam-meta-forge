use std::path::Path;

use gpui_kit::{
    component::{Disableable, IconName, button::ButtonVariants, h_flex, tooltip::Tooltip, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppDetail, ArtworkSlot};

use crate::{
    format::{ArtworkStatus, account_label, artwork_status, artwork_tooltip, can_modify_artwork},
    state::Loading,
    views::{LibraryBrowser, dot, forms::button, icon},
    workflow::ArtworkEdit,
};

const SLOTS: [ArtworkSlot; 5] = [
    ArtworkSlot::Icon,
    ArtworkSlot::Header,
    ArtworkSlot::Hero,
    ArtworkSlot::Logo,
    ArtworkSlot::Capsule,
];

impl LibraryBrowser {
    pub(super) fn assets(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let s = self.strings;
        let art = &detail.artwork;
        let ready_count = SLOTS
            .iter()
            .filter(|&&slot| art.get(slot).is_some())
            .count();
        let account = detail.active_account.as_ref();
        let notice = if matches!(self.state.loading, Some(Loading::Artwork)) {
            Some((p.blue, s.saving_artwork))
        } else if matches!(self.editors.artwork_feedback, Some(Ok(()))) {
            Some((p.enabled, s.saved_profile))
        } else {
            None
        };
        let subtitle = account.map_or_else(
            || s.no_account.to_string(),
            |account| format!("{} · {}", s.steam_account, account_label(account)),
        );
        self.card(
            IconName::GalleryVerticalEnd,
            format!("{}  ·  {ready_count}/5", s.artwork),
        )
        .child(
            v_flex()
                .px(px(12.))
                .py(px(6.))
                .text_size(px(13.))
                .child(
                    h_flex()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .when(account.is_some(), |label| label.truncate())
                                .text_color(if account.is_some() {
                                    p.secondary
                                } else {
                                    p.warning
                                })
                                .child(subtitle),
                        )
                        .when_some(notice, |row, (color, message)| {
                            row.child(div().flex_shrink_0().text_color(color).child(message))
                        }),
                )
                .when(
                    detail.patch.as_ref().is_some_and(|patch| !patch.enabled),
                    |body| {
                        body.child(
                            div()
                                .text_color(p.warning)
                                .text_size(px(12.))
                                .child(s.disabled_hint),
                        )
                    },
                )
                .when_some(
                    self.editors
                        .artwork_feedback
                        .as_ref()
                        .and_then(|result| result.as_ref().err()),
                    |body, error| body.child(div().text_color(p.warning).child(error.clone())),
                )
                .children(SLOTS.map(|slot| self.artwork_row(detail, slot, cx))),
        )
    }

    fn thumbnail(&self, path: Option<&Path>) -> Div {
        let p = self.palette;
        h_flex()
            .w(px(64.))
            .h(px(40.))
            .flex_shrink_0()
            .justify_center()
            .rounded(px(3.))
            .overflow_hidden()
            .bg(p.input)
            .when_some(path, |thumb, path| {
                thumb.child(
                    img(path)
                        .image_cache(&self.artwork_cache)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || {
                            icon(IconName::CircleAlert, p.warning, 16.).into_any_element()
                        }),
                )
            })
            .when(path.is_none(), |thumb| {
                thumb.child(icon(IconName::Frame, p.muted, 16.))
            })
    }

    fn artwork_badge(&self, label: &'static str, color: Hsla) -> Div {
        h_flex()
            .gap(px(5.))
            .text_size(px(12.))
            .text_color(self.palette.secondary)
            .child(dot(color))
            .child(label)
    }

    fn artwork_row(
        &self,
        detail: &AppDetail,
        slot: ArtworkSlot,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let s = self.strings;
        let p = self.palette;
        let status = artwork_status(detail, slot);
        let (label, color) = match status {
            ArtworkStatus::PendingCustom => (s.pending_custom, p.blue),
            ArtworkStatus::PendingClear => (s.pending_clear, p.warning),
            ArtworkStatus::Custom => (s.custom_artwork, p.enabled),
            ArtworkStatus::Official => (s.official, p.secondary),
            ArtworkStatus::Missing => (s.missing, p.muted),
        };
        let tooltip = artwork_tooltip(detail, slot, s);
        let busy = self.state.loading.is_some();
        let can_modify = can_modify_artwork(detail, slot);
        let slot_label = h_flex()
            .items_center()
            .gap(px(5.))
            .whitespace_nowrap()
            .child(s.slot(slot))
            .when(slot.is_icon(), |label| {
                label.child(
                    div()
                        .id("icon-scope-info")
                        .p(px(2.))
                        .rounded(px(4.))
                        .hover(move |s| s.bg(p.panel))
                        .child(icon(IconName::Info, p.secondary, 14.))
                        .tooltip(move |window, cx| Tooltip::new(s.icon_scope).build(window, cx)),
                )
            });
        let modify = button(("modify-art", slot as usize), s.modify)
            .disabled(busy || !can_modify)
            .on_click(cx.listener(move |view, _, _, cx| view.modify_artwork(slot, cx)));
        let actions = h_flex()
            .gap(px(3.))
            .flex_wrap()
            .child(
                div()
                    .id(("modify-art-hint", slot as usize))
                    .when(!can_modify, |wrapper| {
                        wrapper.tooltip(move |window, cx| {
                            Tooltip::new(s.no_icon_hash).build(window, cx)
                        })
                    })
                    .child(modify),
            )
            .when(
                slot.is_grid()
                    && detail.custom_grid.get(slot).is_some()
                    && status != ArtworkStatus::PendingClear,
                |row| {
                    row.child(
                        button(("clear-art", slot as usize), s.clear_artwork)
                            .ghost()
                            .disabled(busy)
                            .tooltip(s.clear_artwork_hint)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit_artwork(slot, ArtworkEdit::Clear, cx)
                            })),
                    )
                },
            )
            .when(
                detail
                    .patch
                    .as_ref()
                    .is_some_and(|p| p.artwork.contains_key(&slot)),
                |row| {
                    row.child(
                        button(("revert-art", slot as usize), s.revert)
                            .ghost()
                            .disabled(busy)
                            .tooltip(s.revert_artwork_hint)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit_artwork(slot, ArtworkEdit::Revert, cx)
                            })),
                    )
                },
            );
        h_flex()
            .id(("artwork", slot as usize))
            .border_t_1()
            .border_color(p.border)
            .gap(px(10.))
            .py(px(8.))
            .child(
                self.thumbnail(detail.artwork.get(slot))
                    .id(("artwork-preview", slot as usize))
                    .when(!tooltip.is_empty(), |thumb| {
                        thumb.tooltip(move |window, cx| {
                            Tooltip::new(tooltip.clone()).build(window, cx)
                        })
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(slot_label)
                            .child(self.artwork_badge(label, color)),
                    )
                    .child(actions),
            )
    }
}
