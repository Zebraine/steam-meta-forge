use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::{
    component::{
        Sizable,
        button::Button,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    *,
};
use smf_core::{AppDetail, AppDlcInfo, LaunchEntry, PatchSet};

use super::LibraryBrowser;
use crate::i18n::Strings;
use crate::{
    editor::{
        MetadataDraft, MetadataField, OS_LIST, OWNS_DLC, RawValueType, commit_dlc_input,
        commit_oslist_input, launch_values, parse_dlc_tokens, parse_oslist_tokens,
        remove_dlc_token, remove_oslist_token, toggle_dlc_token, toggle_oslist_token,
        validate_localized_addition,
    },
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
        placeholder: impl Into<SharedString>,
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

    pub fn input_state(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn set_value(&mut self, value: String, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        self.original = value;
        self.displayed = self.input.read(cx).value();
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
        labeled_input(label, p, self.input(label, p), None)
    }
}

pub(super) fn labeled_input(
    label: &'static str,
    p: ThemePalette,
    input: Div,
    action: Option<AnyElement>,
) -> Div {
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
        .child(match action {
            Some(action) => h_flex()
                .items_center()
                .gap(px(4.))
                .child(input)
                .child(action),
            None => input.w_full().flex_none(),
        })
}

pub(super) struct MetadataForm {
    pub fields: [TextField; 11],
    pub note: TextField,
    pub localized_names: BTreeMap<String, TextField>,
    saved_names: BTreeMap<String, String>,
    pub new_language: TextField,
    pub new_name: TextField,
}

#[derive(PartialEq)]
pub(super) enum Revert<'a> {
    Field(usize),
    Localized(&'a str),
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
        let localized_names = initial
            .localized_names
            .iter()
            .map(|(lang, name)| {
                (
                    lang.clone(),
                    TextField::new(name, s.localized_name, window, cx),
                )
            })
            .collect();
        Self {
            fields,
            note: TextField::new(initial.note, s.note_hint, window, cx),
            localized_names,
            saved_names: initial.localized_names,
            new_language: TextField::new("", "schinese", window, cx),
            new_name: TextField::new("", s.localized_name, window, cx),
        }
    }

    pub fn add_localized_name(
        &mut self,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Result<(), String> {
        let lang = self.new_language.value(cx);
        validate_localized_addition(
            s,
            self.localized_names.keys(),
            &lang,
            &self.new_name.value(cx),
        )?;
        self.new_language = TextField::new("", "schinese", window, cx);
        let name = std::mem::replace(
            &mut self.new_name,
            TextField::new("", s.localized_name, window, cx),
        );
        self.localized_names.insert(lang, name);
        Ok(())
    }

    pub fn draft(&self, s: &Strings, cx: &App) -> Result<MetadataDraft, String> {
        let mut draft = MetadataDraft::default();
        for (field, input) in draft.fields(s).into_iter().zip(&self.fields) {
            *field.value = input.value(cx);
        }
        draft.note = self.note.value(cx);
        draft.localized_names = self
            .localized_names
            .iter()
            .map(|(lang, input)| (lang.clone(), input.value(cx)))
            .collect();
        // Ctrl+S must also validate and include a partially filled Add row.
        let lang = self.new_language.value(cx);
        let name = self.new_name.value(cx);
        if !lang.is_empty() || !name.is_empty() {
            validate_localized_addition(s, draft.localized_names.keys(), &lang, &name)?;
            draft.localized_names.insert(lang, name);
        }
        Ok(draft)
    }

    // Rebase only fields changed by a raw edit or an explicit Revert.
    // Unrelated, unsaved values in this form must survive either action.
    pub fn refresh(
        &mut self,
        app: &AppDetail,
        revert: Option<Revert<'_>>,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) {
        let mut saved = MetadataDraft::from_detail(app);
        for (index, field) in saved.fields(s).into_iter().enumerate() {
            if revert == Some(Revert::Field(index)) || self.fields[index].original != *field.value {
                self.fields[index] = TextField::metadata(field, s, window, cx);
            }
        }
        let mut languages: BTreeSet<_> = self
            .saved_names
            .keys()
            .chain(saved.localized_names.keys())
            .map(String::as_str)
            .collect();
        if let Some(Revert::Localized(lang)) = revert {
            languages.insert(lang);
        }
        for lang in languages {
            let value = saved.localized_names.get(lang);
            if revert == Some(Revert::Localized(lang)) || self.saved_names.get(lang) != value {
                if let Some(name) = value {
                    self.localized_names.insert(
                        lang.to_owned(),
                        TextField::new(name, s.localized_name, window, cx),
                    );
                } else {
                    self.localized_names.remove(lang);
                }
            }
        }
        self.saved_names = saved.localized_names;
    }
}

pub(super) struct LaunchForm {
    pub index: Option<usize>,
    pub original: LaunchEntry,
    pub fields: [TextField; 10],
    pub oslist_tokens: Vec<String>,
    pub oslist_dirty: bool,
    pub ownsdlc_tokens: Vec<String>,
    pub ownsdlc_dirty: bool,
    pub available_dlcs: Vec<AppDlcInfo>,
    _token_events: [Subscription; 2],
}

pub(super) enum TokenEdit<'a> {
    Commit,
    Toggle(&'a str),
    Clear,
    Remove(usize),
}

impl TokenEdit<'_> {
    fn apply(&self, field: usize, tokens: &mut Vec<String>, draft: &str) {
        match *self {
            Self::Remove(index) if field == OS_LIST => remove_oslist_token(tokens, index),
            Self::Remove(index) => remove_dlc_token(tokens, index),
            Self::Clear => tokens.clear(),
            Self::Commit | Self::Toggle(_) if field == OS_LIST => {
                commit_oslist_input(tokens, draft);
                if let Self::Toggle(value) = self {
                    toggle_oslist_token(tokens, value);
                }
            }
            Self::Commit | Self::Toggle(_) => {
                commit_dlc_input(tokens, draft);
                if let Self::Toggle(value) = self {
                    toggle_dlc_token(tokens, value);
                }
            }
        }
    }
}

fn token_placeholder(tokens: &[String], empty: &'static str) -> &'static str {
    if tokens.is_empty() { empty } else { "" }
}

impl LaunchForm {
    pub fn new(
        index: Option<usize>,
        original: LaunchEntry,
        available_dlcs: Vec<AppDlcInfo>,
        s: &Strings,
        window: &mut Window,
        cx: &mut Context<LibraryBrowser>,
    ) -> Self {
        let values = launch_values(&original);
        let oslist_tokens = parse_oslist_tokens(values[OS_LIST]);
        let ownsdlc_tokens = parse_dlc_tokens(values[OWNS_DLC]);
        let fields = std::array::from_fn(|i| {
            let (value, hint) = match i {
                OS_LIST => ("", token_placeholder(&oslist_tokens, s.all_platforms)),
                OWNS_DLC => ("", token_placeholder(&ownsdlc_tokens, s.no_dlc_required)),
                _ => (values[i], ""),
            };
            TextField::new(value, hint, window, cx)
        });
        let events = [OS_LIST, OWNS_DLC].map(|field| {
            cx.subscribe_in(
                &fields[field].input,
                window,
                move |view, input, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. })
                        || matches!(event, InputEvent::Change)
                            && input.read(cx).value().contains(',')
                    {
                        view.edit_launch_tokens(
                            field,
                            input.entity_id(),
                            TokenEdit::Commit,
                            window,
                            cx,
                        );
                    }
                },
            )
        });
        Self {
            index,
            original,
            fields,
            oslist_tokens,
            oslist_dirty: false,
            ownsdlc_tokens,
            ownsdlc_dirty: false,
            available_dlcs,
            _token_events: events,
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
    pub artwork_feedback: Option<Result<(), String>>,
    pub artwork_timer: Option<Task<()>>,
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
            hint(&form.new_name, s.localized_name);
            for input in form.localized_names.values() {
                hint(input, s.localized_name);
            }
        }
        if let Some(form) = &self.raw {
            hint(&form.value, s.value);
        }
        if let Some(form) = &self.launch {
            hint(
                &form.fields[OS_LIST],
                token_placeholder(&form.oslist_tokens, s.all_platforms),
            );
            hint(
                &form.fields[OWNS_DLC],
                token_placeholder(&form.ownsdlc_tokens, s.no_dlc_required),
            );
        }
    }
}

impl LibraryBrowser {
    pub(super) fn edit_launch_tokens(
        &mut self,
        field: usize,
        input_id: EntityId,
        edit: TokenEdit<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.editors.launch else {
            return;
        };
        let text_field = &mut form.fields[field];
        if text_field.input.entity_id() != input_id {
            return;
        }
        let (tokens, dirty, empty) = match field {
            OS_LIST => (
                &mut form.oslist_tokens,
                &mut form.oslist_dirty,
                self.strings.all_platforms,
            ),
            OWNS_DLC => (
                &mut form.ownsdlc_tokens,
                &mut form.ownsdlc_dirty,
                self.strings.no_dlc_required,
            ),
            _ => return,
        };
        edit.apply(field, tokens, &text_field.value(cx));
        // Closing a capsule leaves any partially typed token in place.
        if !matches!(edit, TokenEdit::Remove(_)) {
            text_field.set_value(String::new(), window, cx);
        }
        *dirty = true;
        let hint = token_placeholder(tokens, empty);
        text_field
            .input
            .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        self.editors.feedback = None;
        cx.notify();
    }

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

#[cfg(test)]
mod tests {
    use super::TokenEdit;
    use crate::editor::{OWNS_DLC, parse_dlc_tokens};

    #[test]
    fn dlc_picker_commits_drafts_before_toggling_but_not_on_remove_or_clear() {
        let mut tokens = parse_dlc_tokens("42");
        TokenEdit::Toggle("87").apply(OWNS_DLC, &mut tokens, " 12,42 ");
        assert_eq!(tokens, ["42", "12", "87"]);
        TokenEdit::Toggle("9").apply(OWNS_DLC, &mut tokens, "9");
        assert_eq!(tokens, ["42", "12", "87"]);
        TokenEdit::Remove(1).apply(OWNS_DLC, &mut tokens, "3");
        assert_eq!(tokens, ["42", "87"]);
        TokenEdit::Commit.apply(OWNS_DLC, &mut tokens, "3,");
        assert_eq!(tokens, ["42", "87", "3"]);
        TokenEdit::Clear.apply(OWNS_DLC, &mut tokens, "4");
        assert!(tokens.is_empty());
    }
}
