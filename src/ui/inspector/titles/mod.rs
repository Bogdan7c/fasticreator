//! Свойства титра: текст, шрифт, оформление и анимация.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `view` | Общие значения титров и правки каждому из них |
//! | `rows` | Строки ручек, цветов и переключателей |
//! | `writing` | Поле текста и выделенные в нём буквы |
//! | `font` | Список шрифтов и начертаний |
//! | `styles` | Плитки готовых и сохранённых стилей |
//! | `layers` | Заливка, градиент, обводка, свечение, тень, подложка |
//! | `motion` | Появление, уход и повторяющееся движение |
mod font;
mod layers;
mod motion;
mod rows;
mod styles;
mod view;
mod writing;

use super::{
    rows::{Edits, section_header},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    model::{
        ids::ClipId,
        text::{TextInk, TextParameter, TextRange, TextTemplate},
    },
    state::title_tool::{TextSelection, TitleTool},
    title_styles::TitleStyles,
    widgets::control::Availability,
};
use egui::Ui;

/// Что панель знает о титрах помимо документа.
#[derive(Clone, Copy)]
pub struct TitlePanel<'a> {
    pub tool: &'a TitleTool,
    pub styles: &'a TitleStyles,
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
    ImportFont(FontTarget),
    SaveStyle(Box<TextTemplate>),
    ForgetStyle(String),
}

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TitlePanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let part = selection
        .single_clip()
        .and_then(|clip| panel.tool.part_of(clip));
    let mut rows = rows::TitleRows {
        config,
        selection,
        availability,
        part,
        edits,
    };
    let _ = section_header(ui, config, "Text", None, availability);
    writing::text_editor(ui, &mut rows);
    writing::part_line(ui, &mut rows);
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
    styles::show(ui, &mut rows, panel.styles);
    layers::show(ui, &mut rows);
    motion::show(ui, &mut rows);
}
