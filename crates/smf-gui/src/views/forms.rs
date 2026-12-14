use gpui_kit::{
    component::{
        Sizable,
        button::Button,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    *,
};
use smf_core::{AppDetail, LaunchEntry, PatchSet};

use super::LibraryBrowser;
use crate::i18n::Strings;
use crate::{
    editor::{MetadataDraft, MetadataField, RawValueType, launch_values},
    state::DetailTab,
    theme::ThemePalette,
};

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).small().label(label)
}

pub(super) struct TextField {
    input: Entity<InputState>,
    // Single-line inputs normalize line breaks and tabs. Preserve the exact
    // original text when the user touched a different field.
    original: String,
    displayed: SharedString,
    _events: Subscription,
}

impl TextField {
    pub fn new(
        value: impl Into<String>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Self {
        let original = value.into();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(original.clone())
        });
        let displayed = input.read(cx).value();
        let events = cx.subscribe(&input, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(form) = &mut view.editors.raw
                    && form.path.input == input
                {
                    form.selected = None;
                }
                view.editors.feedback = None;
                cx.notify();
            }
        });
        Self {
            input,
            original,
            displayed,
            _events: events,
        }
    }

    pub fn value(&self, cx: &App) -> String {
        let value = self.input.read(cx).value();
        if value == self.displayed {
            self.original.clone()
        } else {
            value.to_string()
        }
    }

    fn metadata(
        field: MetadataField<'_>,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Self {
        let hint = if field.date { s.unix_hint } else { field.label };
        Self::new(field.value.clone(), hint, window, cx)
    }

    pub fn input(&self, label: &'static str, p: ThemePalette) -> Div {
        div().min_w_0().flex_1().child(
            Input::new(&self.input)
                .aria_label(label)
                .small()
                .bg(p.input),
        )
    }

    pub fn labeled(&self, label: &'static str, p: ThemePalette) -> Div {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.secondary)
                    .child(label),
            )
            .child(self.input(label, p).w_full().flex_none())
    }
}

pub(super) struct MetadataForm {
    pub fields: [TextField; 11],
    pub note: TextField,
}

impl MetadataForm {
    fn new(
        detail: &AppDetail,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Self {
        let mut initial = MetadataDraft::from_detail(detail);
        let fields = initial
            .fields(s)
            .map(|field| TextField::metadata(field, s, window, cx));
        Self {
            fields,
            note: TextField::new(initial.note, s.note_hint, window, cx),
        }
    }

    pub fn draft(&self, s: &Strings, cx: &App) -> MetadataDraft {
        let mut draft = MetadataDraft::default();
        for (field, input) in draft.fields(s).into_iter().zip(&self.fields) {
            *field.value = input.value(cx);
        }
        draft.note = self.note.value(cx);
        draft
    }

    // Rebase only fields changed by a raw edit or an explicit Revert.
    // Unrelated, unsaved values in this form must survive either action.
    pub fn refresh(
        &mut self,
        app: &AppDetail,
        revert: Option<usize>,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) {
        let mut saved = MetadataDraft::from_detail(app);
        for (index, field) in saved.fields(s).into_iter().enumerate() {
            if revert == Some(index) || self.fields[index].original != *field.value {
                self.fields[index] = TextField::metadata(field, s, window, cx);
            }
        }
    }
}

pub(super) struct LaunchForm {
    pub index: Option<usize>,
    pub original: LaunchEntry,
    pub fields: [TextField; 10],
}

impl LaunchForm {
    pub fn new(
        index: Option<usize>,
        original: LaunchEntry,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Self {
        let fields = launch_values(&original).map(|text| TextField::new(text, "", window, cx));
        Self {
            index,
            original,
            fields,
        }
    }
}

pub(super) struct RawForm {
    pub path: TextField,
    pub kind: RawValueType,
    pub value: TextField,
    pub selected: Option<usize>,
}

impl RawForm {
    pub fn new(
        path: String,
        kind: RawValueType,
        value: String,
        selected: Option<usize>,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Self {
        Self {
            path: TextField::new(path, "appinfo/common/name", window, cx),
            kind,
            value: TextField::new(value, s.value, window, cx),
            selected,
        }
    }
}

#[derive(Default)]
pub(super) struct Editors {
    pub metadata: Option<MetadataForm>,
    pub launch: Option<LaunchForm>,
    pub raw: Option<RawForm>,
    pub feedback: Option<Result<bool, String>>,
}

impl Editors {
    // Relabel inputs in place so a live preview never discards an unsaved draft.
    pub(super) fn localize(
        &self,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) {
        let mut hint = |field: &TextField, text: &'static str| {
            field
                .input
                .update(cx, |input, cx| input.set_placeholder(text, window, cx));
        };
        if let Some(form) = &self.metadata {
            for (field, input) in MetadataDraft::default()
                .fields(s)
                .into_iter()
                .zip(&form.fields)
            {
                hint(input, if field.date { s.unix_hint } else { field.label });
            }
            hint(&form.note, s.note_hint);
        }
        if let Some(form) = &self.raw {
            hint(&form.value, s.value);
        }
    }
}

impl LibraryBrowser {
    pub(super) fn prepare_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = &self.state.selected_detail else {
            return;
        };
        match self.state.active_tab {
            DetailTab::Metadata if self.editors.metadata.is_none() => {
                self.editors.metadata = Some(MetadataForm::new(detail, self.strings, window, cx));
            }
            DetailTab::RawVdf if self.editors.raw.is_none() => {
                self.editors.raw = Some(RawForm::new(
                    String::new(),
                    RawValueType::String,
                    String::new(),
                    None,
                    self.strings,
                    window,
                    cx,
                ));
            }
            _ => {}
        }
    }

    pub(super) fn feedback(&self) -> Option<Div> {
        let p = self.palette;
        self.editors.feedback.as_ref().map(|result| {
            let (color, message) = match result {
                Ok(true) => (p.enabled, self.strings.saved_profile),
                Ok(false) => (p.enabled, self.strings.unchanged_profile),
                Err(error) => (p.warning, error.as_str()),
            };
            div()
                .flex_shrink_0()
                .text_color(color)
                .text_size(px(13.))
                .child(message.to_owned())
        })
    }

    pub(super) fn persist(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PatchSet, &AppDetail) -> Result<(), String>,
    ) -> bool {
        let previous = self.state.selected_appid;
        let result = self.state.mutate_active_profile(self.strings, edit);
        let success = result.is_ok();
        cx.notify();
        if previous != self.state.selected_appid {
            self.reveal_selection();
            self.load_detail(cx);
            return success;
        }
        if matches!(result, Ok(true)) {
            self.reveal_selection();
            self.raw_tree = None;
            if self.state.active_tab == DetailTab::RawVdf {
                self.prepare_tab();
            } else if self
                .editors
                .raw
                .as_ref()
                .is_some_and(|form| form.selected.is_some())
            {
                self.editors.raw = None;
            }
        }
        self.editors.feedback = Some(result);
        success
    }
}
