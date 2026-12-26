//! Формула ручки: строка под ней, ссылки на другие ручки и слова об ошибке.
//!
//! В документ уходит каждая понятная правка, поэтому картинка меняется прямо под буквами. Пока в тексте
//! ошибка, действует прежняя формула.
mod draft;
mod pick;
mod words;

use self::{
    draft::{Draft, Verdict},
    pick::Pick,
};
use super::{
    creative::small_button,
    rows::{Edits, ROW_HEIGHT, label_column},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        keyframe::KeyframeParameter,
        lead::{FormulaLink, KnobAddress, Lead, LeadFormula},
        project::Clip,
        time::Time,
    },
    theme::fonts,
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        icons::IconKind,
        menu::menu_row,
    },
};
use egui::{
    Align, Key, Label, Layout, RichText, TextBuffer, TextEdit, Ui,
    text::{CCursor, CCursorRange, CharIndex},
    text_edit::TextEditState,
};
use property::{KnobKind, KnobValue};
use std::ops::Range;

pub(super) use pick::{banner, row as pick_row};

const RIGHT_GAP: f32 = 12.0;
/// Сколько знаков после точки показывать у чисел без своей точности: частей места и цвета.
const PART_DECIMALS: usize = 1;

/// Строка меню у ручки, которой годится формула. Возвращает `true`, когда формулу пора открыть.
pub(super) fn offer_row(
    menu: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    ready: &mut Vec<EditorAction>,
) -> bool {
    let Some(clip) = selection.single_clip() else {
        return false;
    };
    let reader = KnobAddress {
        clip: clip.id(),
        knob: parameter,
    };
    let Some(usual) = selection.document().usual_formula(reader) else {
        return false;
    };
    if !menu_row(menu, "Formula\u{2026}", config).clicked() {
        return false;
    }
    let known = clip.lead(parameter).and_then(Lead::formula);
    let formula = known.unwrap_or(&usual);
    Draft::first(reader, formula).store(menu);
    if known.is_none() {
        ready.push(EditorAction::Command(EditorCommand::LeadClipKnob {
            clip: clip.id(),
            parameter,
            lead: Some(Box::new(Lead::by_formula(usual))),
        }));
    }
    menu.close();
    true
}

/// Предлагать ли формулу этой ручке.
pub(super) fn suits(selection: &InspectorSelection<'_>, parameter: KeyframeParameter) -> bool {
    let reader = |clip: &Clip| KnobAddress {
        clip: clip.id(),
        knob: parameter,
    };
    selection
        .single_clip()
        .is_some_and(|clip| selection.document().takes_formula(reader(clip)))
}

/// Раскрытая формула под строкой своей ручки.
pub(super) struct FormulaRows<'a> {
    pub(super) config: &'a AppConfig,
    pub(super) selection: &'a InspectorSelection<'a>,
    pub(super) clip: &'a Clip,
    pub(super) parameter: KeyframeParameter,
    pub(super) availability: Availability,
}

impl FormulaRows<'_> {
    fn reader(&self) -> KnobAddress {
        KnobAddress {
            clip: self.clip.id(),
            knob: self.parameter,
        }
    }

    fn put(&self, formula: LeadFormula, state: Selection, edits: &mut Edits) {
        let mut lead = Lead::by_formula(formula);
        lead.is_on = state == Selection::Selected;
        edits.commands.push(EditorCommand::LeadClipKnob {
            clip: self.clip.id(),
            parameter: self.parameter,
            lead: Some(Box::new(lead)),
        });
    }

    pub(super) fn show(&self, ui: &mut Ui, lead: &Lead, formula: &LeadFormula, edits: &mut Edits) {
        let state = Selection::of(lead.is_on);
        let top = ui.cursor().top();
        self.switch(ui, state, formula, edits);
        let mut draft = Draft::resumed(ui, self.reader(), formula);
        let verdict = draft.judge(self.selection.document());
        let mistake = match &verdict {
            Verdict::Wrong(mistake) => Some(mistake),
            Verdict::Same | Verdict::Ready(_) => None,
        };
        let is_opened_now = draft.wants_focus;
        self.field(ui, &mut draft, mistake, edits);
        self.answer(ui, mistake, state, formula);
        for link in draft.links.clone() {
            self.link_row(ui, &link);
        }
        self.tools(ui, &mut draft, formula);
        if is_opened_now {
            // Открыли у нижнего края панели: видна должна быть и формула, и её кнопки под ней.
            let opened = ui.max_rect().with_min_y(top);
            let bottom = ui.cursor().top() + ROW_HEIGHT;
            ui.scroll_to_rect(opened.with_max_y(bottom), None);
        }
        if let Verdict::Ready(made) = verdict {
            self.put(made, state, edits);
        }
        draft.store(ui);
    }

    /// Выключенная формула ждёт: ручку ведут её ключи или своё значение.
    fn switch(&self, ui: &mut Ui, state: Selection, formula: &LeadFormula, edits: &mut Edits) {
        let is_whole = formula.links().iter().all(|link| !link.pieces.is_empty());
        let availability = if is_whole || !self.availability.is_enabled() {
            self.availability
        } else {
            Availability::disabled(
                "A control this formula uses is gone. Link it to another one first.",
            )
        };
        ui.horizontal(|row| {
            label_column(row, "Formula", self.config);
            let switch = toggle_switch_with(row, state, "Formula", availability, self.config);
            if switch.clicked() {
                let next = Selection::of(state != Selection::Selected);
                self.put(formula.clone(), next, edits);
                edits.drag.typing_finished = true;
            }
            if state != Selection::Selected {
                let words = if self.clip.keyframe_track(self.parameter).is_some() {
                    "Keyframes are in charge"
                } else {
                    "Its own value is used"
                };
                let note = Label::new(RichText::new(words).color(self.config.theme.text_secondary));
                row.add(note.truncate())
                    .on_hover_text("Turn the formula on to bring back what was here before");
            }
        });
    }

    fn field(
        &self,
        ui: &mut Ui,
        draft: &mut Draft,
        mistake: Option<&formula::Mistake>,
        edits: &mut Edits,
    ) {
        /// Что было в поле, когда в него пришли: туда возвращает `Escape`.
        #[derive(Clone, Default)]
        struct Before(String);
        let id = ui.make_persistent_id("formula-text");
        if draft.wants_focus {
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let letter = |byte: usize| CCursor::new(draft.text[..byte].chars().count());
            let range = CCursorRange::two(letter(draft.selected.start), letter(draft.selected.end));
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), id);
            ui.memory_mut(|memory| memory.request_focus(id));
            draft.wants_focus = false;
        }
        let (config, wrong) = (self.config, mistake.map(|mistake| &mistake.at));
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
            let job = words::laid_out(text.as_str(), wrong, config, width);
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let editor = TextEdit::multiline(&mut draft.text)
            .id(id)
            .font(fonts::digits(words::TEXT_SIZE))
            .desired_rows(1)
            .desired_width(ui.available_width() - RIGHT_GAP)
            .layouter(&mut layouter);
        let enabled = self.availability.is_enabled();
        let output = ui.add_enabled_ui(enabled, |ui| editor.show(ui)).inner;
        let response = output.response.response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, enabled, "Formula text")
        });
        if response.gained_focus() {
            ui.data_mut(|kept| kept.insert_temp(id, Before(draft.text.clone())));
        }
        // Ушли к кнопкам — место в тексте остаётся: туда встанет выбранное.
        if response.has_focus()
            && let Some(range) = output.cursor_range
        {
            draft.selected = bytes(&draft.text, range.as_sorted_char_range());
        }
        // Щелчок по кнопке отнимает у поля клавиатуру, но набранное короче выделенного не станет.
        draft.selected.end = draft.selected.end.min(draft.text.len());
        draft.selected.start = draft.selected.start.min(draft.selected.end);
        if response.lost_focus() {
            edits.drag.typing_finished = true;
            let before = ui.data_mut(|kept| kept.remove_temp::<Before>(id));
            if ui.input(|input| input.key_pressed(Key::Escape))
                && let Some(Before(before)) = before
            {
                draft.selected = before.len()..before.len();
                draft.text = before;
            }
        }
    }

    /// Чему ручка равна прямо сейчас, а если в тексте ошибка — в чём она.
    fn answer(
        &self,
        ui: &mut Ui,
        mistake: Option<&formula::Mistake>,
        state: Selection,
        formula: &LeadFormula,
    ) {
        let theme = &self.config.theme;
        if let Some(mistake) = mistake {
            ui.add(Label::new(RichText::new(&mistake.text).color(theme.accent)).wrap());
            if formula.is_right() && state == Selection::Selected {
                let note = "The last working formula is still used";
                ui.colored_label(theme.text_secondary, note);
            }
            return;
        }
        let value = value_text(self.clip, self.parameter, self.selection.playhead());
        ui.colored_label(theme.text_secondary, format!("= {value}"))
            .on_hover_text("The value at the playhead");
    }

    /// Одна ссылка: имя в формуле, чья это ручка и сколько в ней сейчас.
    fn link_row(&self, ui: &mut Ui, link: &FormulaLink) {
        let document = self.selection.document();
        let playhead = self.selection.playhead();
        let mut pieces = link.pieces.iter().filter_map(|piece| {
            let clip = document.clip(piece.clip)?;
            Some((clip, piece.knob))
        });
        let at_playhead = pieces
            .clone()
            .find(|(clip, _)| clip.timeline().contains(playhead));
        let source = at_playhead.or_else(|| pieces.next());
        let theme = &self.config.theme;
        ui.horizontal(|row| {
            row.set_min_height(ROW_HEIGHT);
            let name = RichText::new(&link.name).font(fonts::digits(words::TEXT_SIZE));
            row.label(name.color(theme.text_primary));
            row.with_layout(Layout::right_to_left(Align::Center), |end| {
                end.add_space(RIGHT_GAP);
                let hint = "Link this name to another control";
                if small_button(end, IconKind::Link, hint, self.availability, self.config) {
                    let pick = Pick {
                        reader: self.reader(),
                        instead: Some(link.name.clone()),
                    };
                    pick.start(end);
                }
                let words = match source {
                    Some((clip, knob)) => {
                        end.colored_label(theme.text_primary, value_text(clip, knob, playhead));
                        let label = clip.parameter_label(knob).unwrap_or_default();
                        if clip.id() == self.clip.id() {
                            format!("{label} of this clip")
                        } else {
                            format!("{label} of {}", clip.title())
                        }
                    }
                    None => "The control is gone".to_owned(),
                };
                end.with_layout(Layout::left_to_right(Align::Center), |middle| {
                    let words = RichText::new(words).color(theme.text_secondary);
                    middle.add(Label::new(words).truncate());
                });
            });
        });
    }

    fn tools(&self, ui: &mut Ui, draft: &mut Draft, formula: &LeadFormula) {
        ui.add_enabled_ui(self.availability.is_enabled(), |ui| {
            ui.horizontal(|row| {
                let hint = "Then click any control, here or in another clip";
                if row
                    .link("Use another control")
                    .on_hover_text(hint)
                    .clicked()
                {
                    let pick = Pick {
                        reader: self.reader(),
                        instead: None,
                    };
                    pick.start(row);
                }
                row.with_layout(Layout::right_to_left(Align::Center), |end| {
                    end.add_space(RIGHT_GAP);
                    let button = end.link("Examples and functions");
                    let place = (formula.gives(), formula.repeats());
                    words::menu(&button, self.config, place, draft);
                });
            });
        });
    }
}

/// Байты строки по номерам букв.
fn bytes(text: &str, letters: Range<CharIndex>) -> Range<usize> {
    let byte = |letter: CharIndex| {
        let mut places = text.char_indices().map(|(byte, _)| byte);
        places.nth(letter.0).unwrap_or(text.len())
    };
    byte(letters.start)..byte(letters.end)
}

/// Значение ручки словами: с её точностью и единицей.
fn value_text(clip: &Clip, parameter: KeyframeParameter, at: Time) -> String {
    let number = |value: f32| match clip.knob_of(parameter).map(property::Knob::kind) {
        Some(KnobKind::Number(number)) => {
            let decimals = usize::from(number.decimals());
            format!("{value:.decimals$}{}", number.unit().suffix())
        }
        _ => format!("{value:.PART_DECIMALS$}"),
    };
    match clip.parameter_at(parameter, at) {
        Some(KnobValue::Flag(true)) => "on".to_owned(),
        Some(KnobValue::Flag(false)) => "off".to_owned(),
        Some(KnobValue::Number(value)) => number(value),
        Some(value) => {
            let parts = value
                .numbers()
                .iter()
                .map(|part| format!("{part:.PART_DECIMALS$}"));
            parts.collect::<Vec<_>>().join(", ")
        }
        None => String::new(),
    }
}
