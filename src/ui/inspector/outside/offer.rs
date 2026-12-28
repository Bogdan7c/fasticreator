//! «Показать снаружи» на любой ручке внутри открытой графики.
//!
//! Пока графика не открыта, предлагать нечего, и ручки ведут себя как обычно.
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        ids::CompoundId,
        keyframe::KeyframeParameter,
        outside::{OutsideWhat, Socket},
        project::{OutsideListEdit, SequenceId},
    },
    ui::inspector::{
        columns::label_width,
        formula, lead,
        rows::{Edits, ROW_HEIGHT, label_column, section_header},
        selection_view::InspectorSelection,
    },
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        menu::{MENU_WIDTH, menu_header, menu_marked_row},
    },
};
use egui::{Popup, Pos2, Rect, Sense, Ui, Vec2};
use property::{Id, Knob, KnobKind};

const LABEL: &str = "Show outside";
const HINT: &str = "Right click: show this control outside the graphic";
const FORMULA_HINT: &str = "Right click: set it with a formula";

/// Ручка, которую можно вынести.
#[derive(Debug, Clone, Copy)]
struct Offer {
    compound: CompoundId,
    socket: Socket,
    /// Она уже снаружи: так её там зовут.
    shown: Option<Id>,
}

impl Offer {
    fn of(selection: &InspectorSelection<'_>, what: OutsideWhat) -> Option<Self> {
        let document = selection.document();
        let SequenceId::Compound(compound) = document.open_sequence() else {
            return None;
        };
        let clip = selection.single_clip()?;
        // Цвета графики снаружи и так видны все.
        let is_paint = matches!(what, OutsideWhat::Knob(KeyframeParameter::Paint(_)));
        if is_paint || !clip.can_be_outside(what) {
            return None;
        }
        let socket = Socket {
            clip: clip.id(),
            what,
        };
        Some(Self {
            compound,
            socket,
            shown: document
                .outside_knob_at(compound, socket)
                .map(|knob| knob.id),
        })
    }

    /// Показать ручку снаружи или убрать её оттуда.
    fn turn(self) -> EditorCommand {
        EditorCommand::EditOutsideList {
            compound: self.compound,
            edit: match self.shown {
                Some(id) => OutsideListEdit::Hide(id),
                None => OutsideListEdit::Show(self.socket),
            },
        }
    }

    fn row(self, menu: &mut Ui, config: &AppConfig, ready: &mut Vec<EditorAction>) {
        if menu_marked_row(menu, LABEL, self.shown.is_some(), config).clicked() {
            ready.push(EditorAction::Command(self.turn()));
            menu.close();
        }
    }
}

/// Пункт в меню, которое у ручки уже есть.
pub(in crate::ui::inspector) fn offer_row(
    menu: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    ready: &mut Vec<EditorAction>,
) {
    if let Some(offer) = Offer::of(selection, OutsideWhat::Knob(parameter)) {
        offer.row(menu, config, ready);
    }
}

/// Картинку выносят переключателем: ручки, на которой открылось бы меню, у неё нет.
pub(in crate::ui::inspector) fn offer_picture(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(offer) = Offer::of(selection, OutsideWhat::Picture) else {
        return;
    };
    section_header(ui, config, "Picture", None, availability);
    let line = ui.horizontal(|line| {
        label_column(line, LABEL, config);
        let state = Selection::of(offer.shown.is_some());
        let label = "Show the picture outside";
        toggle_switch_with(line, state, label, availability, config).clicked()
    });
    if line.inner {
        edits.commands.push(offer.turn());
    }
    line.response
        .on_hover_text("Every copy of the graphic can show its own photo or video in this place");
}

/// Название ручки: подсказка и меню с формулой, а внутри графики ещё и с выносом наружу.
pub(in crate::ui::inspector) fn explain_knob(
    ui: &Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (parameter, knob): (KeyframeParameter, &Knob),
    left_middle: Pos2,
    ready: &mut Vec<EditorAction>,
) {
    // У кривых и диапазонов на месте названия стоят свои кнопки: меню закрыло бы их собой. Оно есть у ромбика.
    let has_label = !matches!(knob.kind(), KnobKind::Curve(_) | KnobKind::Range(_));
    let offer = Offer::of(selection, OutsideWhat::Knob(parameter));
    if !has_label || offer.is_none() && !formula::suits(selection, parameter) {
        super::super::rows::explain(ui, knob, left_middle, config);
        return;
    }
    let width = label_width(ui, ui.available_width(), config);
    let center = left_middle + Vec2::new(width / 2.0, 0.0);
    let place = Rect::from_center_size(center, Vec2::new(width, ROW_HEIGHT));
    let id = ui.make_persistent_id(("knob-label", parameter));
    let label = ui.interact(place, id, Sense::click());
    Popup::context_menu(&label).show(|menu| {
        menu.set_width(MENU_WIDTH);
        menu_header(menu, knob.name(), config);
        lead::offer_formula(menu, config, selection, parameter, ready);
        if let Some(offer) = offer {
            offer.row(menu, config, ready);
        }
    });
    let hint = if offer.is_some() { HINT } else { FORMULA_HINT };
    label.on_hover_text(format!("{}\n{hint}", knob.about()));
}
