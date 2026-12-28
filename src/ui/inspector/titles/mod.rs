//! Свойства титра: текст, шрифт и оформление.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `view` | Общие значения титров и правки каждому из них |
//! | `rows` | Строки ручек, цветов и переключателей |
//! | `writing` | Поле текста и выделенные в нём буквы |
//! | `font` | Список шрифтов и начертаний |
//! | `styles` | Плитки готовых и сохранённых стилей |
//! | `layers` | Заливка, градиент, обводка, свечение, тень, подложка |
mod counter;
mod font;
mod layers;
mod rows;
mod styles;
mod view;
mod writing;

use super::{
    rows::{Edits, section_header},
    selection_view::InspectorSelection,
};
use crate::model::time::Time;
use crate::{
    config::AppConfig,
    model::{
        ids::ClipId,
        project::Clip,
        settings::FrameSize,
        text::{TextInk, TextKind, TextParameter, TextPresentation, TextRange, TextStyle},
    },
    state::title_tool::{CaptionScope, TextSelection, TitleTool},
    title_styles::TitleStyles,
    widgets::control::Availability,
};
use egui::Ui;

/// Что панель знает о титрах помимо документа.
#[derive(Clone, Copy)]
pub struct TitlePanel<'a> {
    pub tool: &'a TitleTool,
    pub styles: &'a TitleStyles,
    /// Сколько бежит число, которому только что включили счёт.
    pub count_length: Time,
}

/// Буквы, которым достанется шрифт.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontTarget {
    pub clips: Vec<ClipId>,
    /// `None` — титры целиком.
    pub part: Option<TextRange>,
}

/// Просьбы, которые исполняет приложение: документ о них не знает.
#[derive(Debug, Clone, PartialEq)]
pub enum TitleRequest {
    Select(TextSelection),
    Deselect,
    /// Кому достаётся вид субтитра, сделанного из речи.
    StyleCaptions(CaptionScope),
    ImportFont(FontTarget),
    /// Сохранить вид титра этого клипа, каким он виден в миг `at`.
    SaveStyle {
        clip: ClipId,
        name: String,
        at: Time,
    },
    ForgetStyle(String),
}

/// Текст, шрифт и готовые виды.
pub(super) fn show_writing(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TitlePanel<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    let part = selected_letters(selection, panel);
    let mut rows = title_rows(config, selection, part, frame, availability, edits);
    writing::heading(ui, &mut rows);
    writing::text_editor(ui, &mut rows);
    if rows.part.is_none() && selection.clips().any(Clip::is_caption) {
        caption_scope(ui, &mut rows, panel.tool.caption_scope());
    }
    rows.font(ui);
    rows.face(ui);
    if rows.part.is_some() {
        rows.part_size(ui);
        rows.part_color(ui);
    } else {
        rows.knob(ui, TextParameter::Size, "Size");
        rows.color(ui, TextInk::Fill, "Color");
    }
    rows.knob(ui, TextParameter::LetterSpacing, "Letter spacing");
    rows.knob(ui, TextParameter::LineSpacing, "Line spacing");
    rows.alignment(ui);
    counter::show(ui, &mut rows, panel.count_length);
    styles::show(ui, &mut rows, panel.styles);
}

/// Оформление букв по частям.
pub(super) fn show_layers(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TitlePanel<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    let part = selected_letters(selection, panel);
    let mut rows = title_rows(config, selection, part, frame, availability, edits);
    layers::show(ui, &mut rows);
}

/// Место для строк. Стоит рядом с местом клипа: это о раскладке, а не о виде букв.
pub(super) fn show_room(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    section_header(ui, config, "Text box", None, availability);
    title_rows(config, selection, None, frame, availability, edits).room(ui);
}

/// Буквы, выделенные у единственного титра.
fn selected_letters(
    selection: &InspectorSelection<'_>,
    panel: TitlePanel<'_>,
) -> Option<TextRange> {
    let clip = selection.single_clip()?;
    panel.tool.part_of(clip)
}

fn title_rows<'a, 'project>(
    config: &'a AppConfig,
    selection: &'a InspectorSelection<'project>,
    part: Option<TextRange>,
    frame: FrameSize,
    availability: Availability,
    edits: &'a mut Edits,
) -> rows::TitleRows<'a, 'project> {
    let mut titles = selection.clips().filter_map(Clip::text_presentation);
    let kind = titles.next().map_or(TextKind::Title, |text| text.kind());
    let untouched = TextPresentation::new(kind, TextStyle::default()).fitted_to(frame);
    rows::TitleRows {
        config,
        selection,
        availability,
        // В виде графики обычное — то, что стоит в первом виде.
        usual: super::own_look::beneath(selection)
            .and_then(Clip::text_presentation)
            .map_or_else(|| untouched.style().clone(), |text| text.style().clone()),
        part,
        edits,
    }
}

/// Вид субтитров из речи общий, пока не попросят иначе.
fn caption_scope(ui: &mut Ui, rows: &mut rows::TitleRows<'_, '_>, current: CaptionScope) {
    let choices = [
        (CaptionScope::All, "All captions"),
        (CaptionScope::This, "This one"),
    ];
    if let Some(scope) = rows.choice(ui, "Applies to", &choices, Some(current)) {
        rows.edits.title = Some(TitleRequest::StyleCaptions(scope));
    }
}
