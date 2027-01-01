//! Ручки графики, вынесенные наружу.
//!
//! Снаружи — строки одной копии: точка говорит «здесь по-своему», стрелка возвращает как внутри.
//! Внутри — список того, что видно снаружи ([`list`]), и пункт меню на каждой ручке ([`offer`]).
mod list;
mod offer;

pub(super) use list::{is_open, show as show_list};
pub(super) use offer::{explain_knob, offer_picture, offer_row};

use super::{
    knob_owner::KnobOwner,
    knobs::{self, GroupAtFirst, KnobPanel, RARE},
    rows::{Edits, RIGHT_MARGIN, combo_row, key_slot, label_column, reset_beside, section_header},
    selection_view::InspectorSelection,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        ids::{ClipId, MediaId},
        media::{MediaKind, MediaSource},
        outside::{FaceKnob, OutsideChoices, OutsideValue},
        project::{Clip, OutsideEdit, Project},
    },
    widgets::{control::Availability, menu::menu_marked_row},
};
use egui::{Key, Pos2, TextEdit, Ui};
use property::Knob;

/// Столько ручек видно сразу. У большой схемы остальные лежат под «More».
const SHOWN_AT_ONCE: usize = 8;
/// От подписей до точки «здесь по-своему»: она стоит на поле панели, как цепочка связи.
const DOT_GAP: f32 = 5.0;
const DOT_RADIUS: f32 = 2.2;

/// Строки выделенной копии. Ничего не вынесено — раздела нет.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let Some(outside) = clip.outside() else {
        return;
    };
    let face = outside.face();
    if face.is_empty() {
        return;
    }
    let knobs: Vec<Knob> = face.iter().filter_map(|known| known.knob.clone()).collect();
    let rows = CopyRows {
        document: selection.document(),
        clip,
        outside,
        panel: KnobPanel {
            config,
            owner: KnobOwner::Outside {
                selection,
                clip,
                knobs: &knobs,
            },
            availability,
            frame_aspect: selection.document().settings().frame_size().aspect_ratio(),
        },
    };
    section_header(ui, config, "Controls", None, availability);
    let (first, rest) = face.split_at(face.len().min(SHOWN_AT_ONCE));
    for known in first {
        rows.row(ui, known, edits);
    }
    if !rest.is_empty() && knobs::group_header(ui, RARE, GroupAtFirst::Folded, config) {
        for known in rest {
            rows.row(ui, known, edits);
        }
    }
    rows.summary(ui, edits);
}

struct CopyRows<'a> {
    document: &'a Project,
    clip: &'a Clip,
    outside: &'a OutsideChoices,
    panel: KnobPanel<'a>,
}

impl CopyRows<'_> {
    fn row(&self, ui: &mut Ui, known: &FaceKnob, edits: &mut Edits) {
        match (&known.home, &known.knob) {
            (OutsideValue::Words(home), _) => self.words(ui, known, home, edits),
            (OutsideValue::Knob(_), Some(knob)) => knobs::show_knob(ui, &self.panel, knob, edits),
            (OutsideValue::Picture(home), _) => self.picture(ui, known, *home, edits),
            // Описание есть у каждой ручки.
            (OutsideValue::Knob(_), None) => {}
        }
    }

    /// Поле растёт вместе с текстом: Enter начинает новую строку, как у самого титра.
    fn words(&self, ui: &mut Ui, known: &FaceKnob, home: &str, edits: &mut Edits) {
        let KnobPanel {
            config,
            availability,
            ..
        } = self.panel;
        let current = self.outside.words_of(known.id).unwrap_or(home);
        let mut typed = current.to_owned();
        let id = ui.make_persistent_id(("outside-words", known.id.as_str()));
        let line = ui.horizontal(|line| {
            line.set_width(line.available_width());
            let right = line.max_rect().right();
            label_column(line, &known.name, config);
            let field = TextEdit::multiline(&mut typed)
                .id(id)
                .desired_rows(1)
                .desired_width(line.available_width() - RIGHT_MARGIN)
                .hint_text(first_line(home));
            let field = line.add_enabled(availability.is_enabled(), field);
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &known.name)
            });
            (field, right)
        });
        let (field, right) = line.inner;
        if field.gained_focus() {
            ui.data_mut(|kept| kept.insert_temp(id, Before(current.to_owned())));
        }
        if field.lost_focus() {
            edits.drag.typing_finished = true;
            let before = ui.data_mut(|kept| kept.remove_temp::<Before>(id));
            if ui.input(|input| input.key_pressed(Key::Escape))
                && let Some(Before(before)) = before
            {
                typed = before;
            }
        }
        let slot = key_slot(right, field.rect.top() + field.rect.height().min(ROW) / 2.0);
        if self.outside.is_changed(known.id) {
            dot(ui, config, slot.center().y);
            if deed::leading(ui, &["outside.reset"], |ui| {
                reset_beside(ui, config, slot, &known.name, availability)
            }) {
                edits.commands.push(self.edit(OutsideEdit::Reset(known.id)));
                return;
            }
        }
        if typed != current {
            let value = OutsideValue::Words(typed);
            let edit = OutsideEdit::Put(vec![(known.id, value)]);
            edits.commands.push(self.edit(edit));
        }
    }

    /// Картинку выбирают из библиотеки проекта: новая встаёт на место прежней и закрывает его целиком.
    fn picture(&self, ui: &mut Ui, known: &FaceKnob, home: MediaId, edits: &mut Edits) {
        let KnobPanel {
            config,
            availability,
            ..
        } = self.panel;
        let current = self.outside.picture_of(known.id).unwrap_or(home);
        let name = self.document.media_source(current).map(MediaSource::name);
        let shown = name.unwrap_or("Missing file");
        let mut chosen = None;
        let row = combo_row(ui, config, &known.name, shown, availability, |menu| {
            let sources = self.document.media_sources().iter();
            for source in sources.filter(|source| source.streams().has(MediaKind::Video)) {
                let is_current = source.id() == current;
                if menu_marked_row(menu, source.name(), is_current, config).clicked() {
                    chosen = Some(source.id());
                }
            }
        });
        let slot = key_slot(row.right(), row.center().y);
        let mut edit = chosen
            .filter(|media| *media != current)
            .map(|media| OutsideEdit::Put(vec![(known.id, OutsideValue::Picture(media))]));
        if self.outside.is_changed(known.id) {
            dot(ui, config, slot.center().y);
            if reset_beside(ui, config, slot, &known.name, availability) {
                edit = Some(OutsideEdit::Reset(known.id));
            }
        }
        edits.commands.extend(edit.map(|edit| self.edit(edit)));
    }

    /// Сколько здесь своего и как от всего отказаться.
    fn summary(&self, ui: &mut Ui, edits: &mut Edits) {
        let changed = self.outside.changed();
        if changed == 0 {
            return;
        }
        let KnobPanel {
            config,
            availability,
            ..
        } = self.panel;
        ui.horizontal(|line| {
            let note = format!("{changed} changed in this copy");
            line.colored_label(config.theme.text_secondary, note);
            let reset = line
                .add_enabled(availability.is_enabled(), egui::Link::new("Reset all"))
                .leads_to(&["outside.reset_all"]);
            if reset.clicked() {
                edits.commands.push(self.edit(OutsideEdit::ResetAll));
            }
        });
    }

    fn edit(&self, edit: OutsideEdit) -> EditorCommand {
        let clip: ClipId = self.clip.id();
        EditorCommand::EditOutside { clip, edit }
    }
}

/// Высота одной строки текста: сброс стоит у первой, какой бы длинной ни была надпись.
const ROW: f32 = 22.0;

/// Текст до начала набора: к нему возвращает Escape.
#[derive(Debug, Clone, Default)]
struct Before(String);

fn first_line(words: &str) -> &str {
    words.lines().next().unwrap_or_default()
}

pub(super) fn dot_center(ui: &Ui, middle: f32) -> Pos2 {
    Pos2::new(ui.max_rect().left() - DOT_GAP, middle)
}

/// Точка перед названием: ручка стоит не так, как внутри графики.
pub(super) fn dot(ui: &Ui, config: &AppConfig, middle: f32) {
    let center = dot_center(ui, middle);
    ui.painter()
        .circle_filled(center, DOT_RADIUS, config.theme.accent);
}
