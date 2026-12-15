use gpui_kit::{
    component::{
        Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppDetail, LaunchEntry, PatchOp};

use crate::{
    editor::{
        OS_LIST, OWNS_DLC, current_steam_platform, dlc_capsule_label, dlc_contains,
        editable_metadata, format_launch_picked_path, launch_from_values, launch_game_dir,
        launch_rows, launch_values, move_launch_entry, next_launch_id, oslist_contains,
        oslist_display_label, remove_launch_entry, revert_launch_entries, save_launch_entries,
        upsert_launch_entry,
    },
    views::{
        LibraryBrowser,
        forms::{LaunchForm, TokenEdit, button, labeled_input},
        icon, prompt_path,
    },
};

const EXECUTABLE: usize = 1;
const WORKING_DIR: usize = 3;

impl LibraryBrowser {
    fn edit_launch(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.editors.feedback = None;
        if self
            .editors
            .launch
            .as_ref()
            .is_some_and(|form| form.index == index)
        {
            self.editors.launch = None;
        } else if let Some(detail) = &self.state.selected_detail {
            let metadata = editable_metadata(detail);
            let entries = &metadata.launch_entries;
            let entry = match index {
                Some(i) => entries[i].clone(),
                None => {
                    self.detail_scroll.set_offset(Point::default());
                    LaunchEntry {
                        id: next_launch_id(entries),
                        ..Default::default()
                    }
                }
            };
            let dlcs = self
                .state
                .library
                .as_ref()
                .map(|library| library.catalog.dlcs_for_app(detail.appid))
                .unwrap_or_default();
            self.editors.launch = Some(LaunchForm::new(
                index,
                entry,
                dlcs,
                self.strings,
                window,
                cx,
            ));
        }
        cx.notify();
    }

    fn update_launch(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Vec<LaunchEntry>) -> Result<(), String>,
    ) {
        if self.persist(cx, |patches, detail| {
            let mut entries = editable_metadata(detail).launch_entries.clone();
            edit(&mut entries)?;
            save_launch_entries(patches, detail, entries);
            Ok(())
        }) {
            self.editors.launch = None;
        }
    }

    pub(in crate::views) fn save_launch(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.editors.launch else {
            return;
        };
        let index = form.index;
        let entry = launch_from_values(
            &form.original,
            form.fields.each_ref().map(|f| f.value(cx)),
            &form.oslist_tokens,
            form.oslist_dirty,
            &form.ownsdlc_tokens,
            form.ownsdlc_dirty,
        );
        let s = self.strings;
        self.update_launch(cx, |entries| upsert_launch_entry(s, entries, index, entry));
    }

    fn browse_launch_path(
        &mut self,
        field: usize,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picking_launch_path || self.state.loading.is_some() || self.modal.is_some() {
            return;
        }
        let (Some(detail), Some(form)) = (&self.state.selected_detail, &self.editors.launch) else {
            return;
        };
        let appid = detail.appid;
        let index = form.index;
        let input_id = form.fields[field].input_state().entity_id();
        let directory = field == WORKING_DIR;
        let game_dir = launch_game_dir(detail);
        self.picking_launch_path = true;
        self.editors.feedback = None;
        cx.notify();
        let picker = prompt_path(prompt, directory, self.strings, cx);
        cx.spawn_in(window, async move |view, cx| {
            let result = match picker.await {
                Ok(Some(path)) => {
                    // Resolving symlinks may touch a slow Steam library drive.
                    let value = cx
                        .background_spawn(async move {
                            format_launch_picked_path(&path, game_dir.as_deref(), directory)
                        })
                        .await;
                    Ok(Some(value))
                }
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            _ = view.update_in(cx, |view, window, cx| {
                view.picking_launch_path = false;
                cx.notify();
                let Some(form) = &mut view.editors.launch else {
                    return;
                };
                // The same app and entry can have a newly opened draft.
                if view.state.selected_appid != Some(appid)
                    || form.index != index
                    || form.fields[field].input_state().entity_id() != input_id
                {
                    return;
                }
                match result {
                    Ok(Some(value)) => form.fields[field].set_value(value, window, cx),
                    Ok(None) => {}
                    Err(error) => view.editors.feedback = Some(Err(error)),
                }
            });
        })
        .detach();
    }

    fn select_launch_option(
        &mut self,
        field: usize,
        input_id: EntityId,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(field, OS_LIST | OWNS_DLC) {
            let edit = if value.is_empty() {
                TokenEdit::Clear
            } else {
                TokenEdit::Toggle(value)
            };
            self.edit_launch_tokens(field, input_id, edit, window, cx);
        } else if let Some(form) = &mut self.editors.launch
            && form.fields[field].input_state().entity_id() == input_id
        {
            form.fields[field].set_value(value.into(), window, cx);
            self.editors.feedback = None;
            cx.notify();
        }
    }

    fn launch_field_action(
        &self,
        form: &LaunchForm,
        field: usize,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let s = self.strings;
        let input_id = form.fields[field].input_state().entity_id();
        let trigger = || Button::new(("launch-field", input_id)).small().ghost();
        if matches!(field, EXECUTABLE | WORKING_DIR) {
            let prompt = if field == WORKING_DIR {
                s.browse_work_dir
            } else {
                s.browse_executable
            };
            return Some(
                trigger()
                    .icon(IconName::FolderOpen)
                    .tooltip(prompt)
                    .accessibility_label(prompt)
                    .disabled(self.picking_launch_path)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.browse_launch_path(field, prompt, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        if field != OWNS_DLC && s.launch_presets(field).len() == 0 {
            return None;
        }
        let dropdown = trigger().icon(IconName::ChevronDown);
        if field == OWNS_DLC && form.available_dlcs.is_empty() && form.ownsdlc_tokens.is_empty() {
            return Some(
                div()
                    .id(("no-dlcs", input_id))
                    .tooltip(move |window, cx| Tooltip::new(s.no_dlcs_found).build(window, cx))
                    .child(dropdown.disabled(true).accessibility_label(s.no_dlcs_found))
                    .into_any_element(),
            );
        }
        let hint = if field == OWNS_DLC {
            s.select_dlcs
        } else {
            s.choose_preset
        };
        let view = cx.weak_entity();
        Some(
            dropdown
                .tooltip(hint)
                .accessibility_label(format!("{} · {hint}", s.launch_labels()[field]))
                .dropdown_menu(move |mut menu, _, cx| {
                    let Some(browser) = view.upgrade() else {
                        return menu;
                    };
                    let Some(form) = &browser.read(cx).editors.launch else {
                        return menu;
                    };
                    let current = form.fields[field].input_state().read(cx).value();
                    menu = menu.scrollable(true).max_h(px(340.));
                    let choice = |value: SharedString, label: SharedString| {
                        let view = view.clone();
                        let selected = match field {
                            OS_LIST if value.is_empty() => {
                                form.oslist_tokens.is_empty() && current.trim().is_empty()
                            }
                            OS_LIST => oslist_contains(&form.oslist_tokens, &value),
                            OWNS_DLC if value.is_empty() => {
                                form.ownsdlc_tokens.is_empty() && current.trim().is_empty()
                            }
                            OWNS_DLC => dlc_contains(&form.ownsdlc_tokens, &value),
                            _ => current == value,
                        };
                        PopupMenuItem::new(label).checked(selected).on_click(
                            move |_, window, cx| {
                                _ = view.update(cx, |view, cx| {
                                    view.select_launch_option(field, input_id, &value, window, cx);
                                });
                            },
                        )
                    };
                    if field == OWNS_DLC {
                        for dlc in &form.available_dlcs {
                            menu = menu.item(choice(
                                dlc.appid.to_string().into(),
                                s.dlc_option_label(dlc).into(),
                            ));
                        }
                        menu = menu.item(choice("".into(), s.clear_dlcs.into()));
                    } else {
                        for (value, label) in s.launch_presets(field) {
                            menu = menu.item(choice(value.into(), label.into()));
                        }
                    }
                    menu
                })
                .anchor(Anchor::TopRight)
                .into_any_element(),
        )
    }

    fn token_input(&self, form: &LaunchForm, field: usize, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let s = self.strings;
        let input = form.fields[field].input_state();
        let input_id = input.entity_id();
        let (tokens, remove_id, label_id) = if field == OWNS_DLC {
            (&form.ownsdlc_tokens, "remove-dlc", "dlc-label")
        } else {
            (&form.oslist_tokens, "remove-os", "os-label")
        };
        let pills = tokens.iter().enumerate().map(|(index, token)| {
            let (label, tooltip) = if field == OWNS_DLC {
                let dlc = self
                    .state
                    .library
                    .as_ref()
                    .and_then(|library| library.catalog.dlc_info(token.parse().ok()?));
                let name = dlc
                    .as_ref()
                    .and_then(|dlc| dlc.display_name())
                    .filter(|n| !n.is_empty());
                (
                    dlc_capsule_label(token, name),
                    name.map(|name| format!("{name} ({token})")),
                )
            } else {
                (oslist_display_label(token).to_owned(), None)
            };
            let remove = Button::new((remove_id, index))
                .ghost()
                .with_size(px(16.))
                .icon(IconName::Close)
                .tooltip(s.remove)
                .accessibility_label(format!("{} · {label}", s.remove))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.edit_launch_tokens(field, input_id, TokenEdit::Remove(index), window, cx);
                }));
            h_flex()
                .items_center()
                .max_w_full()
                .gap(px(4.))
                .px(px(8.))
                .py(px(1.))
                .rounded_full()
                .bg(p.accent.opacity(0.16))
                .border_1()
                .border_color(p.accent.opacity(0.35))
                .text_size(px(12.))
                .text_color(p.text)
                .child(
                    div()
                        .id((label_id, index))
                        .min_w_0()
                        .truncate()
                        .child(label)
                        .when_some(tooltip, |label, tooltip| {
                            label.tooltip(move |window, cx| {
                                Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                        }),
                )
                .child(remove)
        });
        h_flex()
            .flex_1()
            .min_w_0()
            .min_h(px(28.))
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .py(px(3.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.input_border)
            .bg(p.input)
            .children(pills)
            .child(
                div().flex_1().min_w(px(64.)).child(
                    Input::new(input)
                        .aria_label(s.launch_labels()[field])
                        .appearance(false)
                        .small()
                        .p_0()
                        .h(px(20.)),
                ),
            )
    }

    fn launch_field(&self, form: &LaunchForm, field: usize, cx: &Context<Self>) -> Div {
        let label = match field {
            0 => self.strings.id_required,
            EXECUTABLE => self.strings.executable_required,
            _ => self.strings.launch_labels()[field],
        };
        let input = if matches!(field, OS_LIST | OWNS_DLC) {
            self.token_input(form, field, cx)
        } else {
            form.fields[field].input(label, self.palette)
        };
        labeled_input(
            label,
            self.palette,
            input,
            self.launch_field_action(form, field, cx),
        )
    }

    fn launch_form(&self, form: &LaunchForm, cx: &Context<Self>) -> Div {
        let p = self.palette;
        v_flex()
            .gap(px(12.))
            .p(px(14.))
            .children(
                (0..self.strings.launch_labels().len())
                    .step_by(2)
                    .map(|index| {
                        h_flex()
                            .items_start()
                            .gap(px(12.))
                            .child(self.launch_field(form, index, cx))
                            .child(self.launch_field(form, index + 1, cx))
                    }),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("save-launch", self.strings.save_entry)
                            .primary()
                            .on_click(cx.listener(|view, _, _, cx| view.save_launch(cx))),
                    )
                    .child(
                        button("cancel-launch", self.strings.cancel).on_click(cx.listener(
                            |view, _, _, cx| {
                                view.editors.launch = None;
                                view.editors.feedback = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.secondary)
                            .child(self.strings.preserved(form.original.extra_fields.len())),
                    ),
            )
            .children(self.feedback())
    }

    pub(super) fn launch_menu(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let metadata = editable_metadata(detail);
        let entries = &metadata.launch_entries;
        let has_patch = detail.patch.as_ref().is_some_and(|app| {
            app.ops
                .iter()
                .any(|op| matches!(op, PatchOp::ReplaceLaunchEntries { .. }))
        });
        let form = self.editors.launch.as_ref();
        let filtered = self.state.launch_current_platform_only;
        let platform = if filtered {
            current_steam_platform()
        } else {
            ""
        };
        let rows = launch_rows(entries, platform, form.and_then(|f| f.index));
        let label = self.strings.current_platform_only;
        let filter_label = if filtered && !entries.is_empty() {
            format!("{label} ({}/{})", rows.len(), entries.len())
        } else {
            label.to_owned()
        };
        let toolbar = h_flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                button("add-launch", self.strings.add_launch)
                    .primary()
                    .disabled(form.is_some())
                    .on_click(
                        cx.listener(|view, _, window, cx| view.edit_launch(None, window, cx)),
                    ),
            )
            .child(
                button("revert-launch", self.strings.revert_launch)
                    .disabled(!has_patch || form.is_some())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.persist(cx, |patches, detail| {
                            revert_launch_entries(patches, detail.appid);
                            Ok(())
                        });
                    })),
            )
            .child(
                button("launch-platform-filter", filter_label)
                    .when(filtered, |button| button.primary())
                    .disabled(form.is_some())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.state.launch_current_platform_only =
                            !view.state.launch_current_platform_only;
                        cx.notify();
                    })),
            );
        let card = || {
            v_flex()
                .flex_shrink_0()
                .bg(p.card)
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .overflow_hidden()
        };
        let header = || {
            h_flex()
                .bg(p.panel)
                .gap(px(6.))
                .px(px(14.))
                .h(px(43.))
                .child(icon(IconName::SquareTerminal, p.blue, 16.))
        };
        v_flex()
            .gap(px(14.))
            .child(toolbar)
            .when(form.is_none(), |s| s.children(self.feedback()))
            .when_some(form.filter(|f| f.index.is_none()), |s, f| {
                s.child(
                    card()
                        .child(header().child(self.strings.new_launch))
                        .child(self.launch_form(f, cx)),
                )
            })
            .when(rows.is_empty() && form.is_none(), |s| {
                let message = if entries.is_empty() {
                    self.strings.no_launch
                } else {
                    self.strings.no_platform_launch
                };
                s.child(div().text_color(p.secondary).child(message))
            })
            .children(rows.into_iter().map(|row| {
                let index = row.index;
                let entry = &entries[index];
                let editing = form.filter(|f| f.index == Some(index));
                let arrow =
                    |id: &'static str, name, tooltip: &'static str, target: Option<usize>| {
                        Button::new((id, index))
                            .small()
                            .ghost()
                            .icon(name)
                            .tooltip(tooltip)
                            .disabled(target.is_none() || form.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let message = view.strings.cannot_move;
                                view.update_launch(cx, |entries| {
                                    move_launch_entry(entries, index, target).ok_or(message)?;
                                    Ok(())
                                });
                            }))
                    };
                let head = header()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{}  ·  {}", self.strings.launch_id, entry.id)),
                    )
                    .child(arrow("up", IconName::ArrowUp, self.strings.move_up, row.up))
                    .child(arrow(
                        "down",
                        IconName::ArrowDown,
                        self.strings.move_down,
                        row.down,
                    ))
                    .child(
                        button(
                            ("edit", index),
                            if editing.is_some() {
                                self.strings.collapse
                            } else {
                                self.strings.edit
                            },
                        )
                        .disabled(form.is_some() && editing.is_none())
                        .on_click(cx.listener(
                            move |view, _, window, cx| view.edit_launch(Some(index), window, cx),
                        )),
                    )
                    .child(
                        button(("delete", index), self.strings.delete)
                            .ghost()
                            .disabled(form.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.update_launch(cx, |entries| {
                                    remove_launch_entry(entries, index);
                                    Ok(())
                                });
                            })),
                    );
                let body = if let Some(form) = editing {
                    self.launch_form(form, cx)
                } else {
                    let fields = self
                        .strings
                        .launch_labels()
                        .into_iter()
                        .zip(launch_values(entry))
                        .skip(1);
                    v_flex()
                        .px(px(16.))
                        .py(px(8.))
                        .children(
                            fields
                                .filter(|(label, value)| {
                                    *label == self.strings.executable || !value.is_empty()
                                })
                                .map(|(label, value)| self.field(label, Some(value))),
                        )
                        .child(self.field(
                            self.strings.extra_fields,
                            Some(&format!(
                                "{} · {}",
                                entry.extra_fields.len(),
                                self.strings.retained
                            )),
                        ))
                };
                card().child(head).child(body)
            }))
    }
}
