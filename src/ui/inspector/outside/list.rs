//! Что графика показывает снаружи. Список виден внутри открытой графики, пока в ней ничего не выделено:
//! тогда и правят её саму, а не её части.
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        ids::CompoundId,
        project::{ListedKnob, OutsideListEdit, Project, SequenceId},
    },
    theme::fonts,
    ui::inspector::rows::{Edits, ROW_HEIGHT, section_header},
    widgets::{
        chrome::{IconButtonSpec, icon_button_with, report_button_accessibility},
        control::{Availability, Selection},
        icons::IconKind,
    },
};
use egui::{Key, Label, Pos2, Response, Sense, Stroke, TextEdit, Ui, Vec2, vec2};
use property::Id;

const ABOUT: &str = "Every copy can have its own value here. Text and colors appear by themselves. \
     Right click any other control inside to add it.";
const NOTHING: &str = "Nothing yet. Add a title, or right click a control inside.";
const REMOVE_BUTTON: f32 = 20.0;
/// Место, за которое строку тянут.
const GRIP: Vec2 = vec2(14.0, ROW_HEIGHT);
const GRIP_DOT: f32 = 1.2;
const GRIP_STEP: f32 = 4.0;
const DROP_LINE: f32 = 2.0;
const ROW_GAP: f32 = 4.0;
const TITLE_GAP: f32 = 8.0;
const TITLE_SIZE: f32 = 13.0;

/// Строка, которую несут мышью.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Carried(Id);

/// Имя, которое набирают.
#[derive(Debug, Clone)]
struct Typed(String);

/// Открыт ли монтаж, у которого есть копии снаружи.
pub(in crate::ui::inspector) fn is_open(document: &Project) -> bool {
    document.open_sequence() != SequenceId::Root
}

pub(in crate::ui::inspector) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    document: &Project,
    edits: &mut Edits,
) {
    let SequenceId::Compound(compound) = document.open_sequence() else {
        return;
    };
    let availability = Availability::enabled();
    // Сверху имя, как у выделенного клипа: правят сейчас весь этот монтаж.
    if let Some(open) = document.compounds().iter().find(|it| it.id() == compound) {
        ui.add_space(TITLE_GAP);
        let name = fonts::strong(open.name(), TITLE_SIZE, config.theme.text_primary);
        ui.add(Label::new(name).truncate());
    }
    section_header(ui, config, "Shown outside", None, availability);
    let listed = document.outside_list(compound);
    let (shown, hidden): (Vec<_>, Vec<_>) = listed.into_iter().partition(|knob| knob.is_shown);
    let list = OutsideList {
        config,
        compound,
        availability,
    };
    let about = if shown.is_empty() { NOTHING } else { ABOUT };
    ui.colored_label(config.theme.text_secondary, about);
    ui.add_space(ROW_GAP);
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    for (place, knob) in shown.iter().enumerate() {
        list.row(ui, place, knob, edits);
    }
    if !hidden.is_empty() {
        ui.add_space(ROW_GAP);
        ui.colored_label(config.theme.text_secondary, "Not shown");
        for knob in &hidden {
            list.hidden_row(ui, knob, edits);
        }
    }
}

struct OutsideList<'a> {
    config: &'a AppConfig,
    compound: CompoundId,
    availability: Availability,
}

impl OutsideList<'_> {
    fn command(&self, edit: OutsideListEdit) -> EditorCommand {
        EditorCommand::EditOutsideList {
            compound: self.compound,
            edit,
        }
    }

    fn row(&self, ui: &mut Ui, place: usize, knob: &ListedKnob, edits: &mut Edits) {
        let line = ui.horizontal(|line| {
            line.set_width(line.available_width());
            self.grip(line, knob);
            let room = line.available_width() - REMOVE_BUTTON - line.spacing().item_spacing.x * 2.0;
            self.name(line, room, knob, edits);
            let hint = format!("Stop showing {}", knob.name);
            let remove = IconButtonSpec {
                size: REMOVE_BUTTON,
                kind: IconKind::Close,
                color: self.config.theme.text_secondary,
                selection: Selection::Normal,
                tooltip: &hint,
            };
            if deed::leading(line, &["outside_list.hide"], |line| {
                icon_button_with(line, remove, self.availability, self.config)
            })
            .clicked()
            {
                edits
                    .commands
                    .push(self.command(OutsideListEdit::Hide(knob.id)));
            }
        });
        self.receive(ui, &line.response, place, knob, edits);
    }

    fn grip(&self, line: &mut Ui, knob: &ListedKnob) {
        let (area, _) = line.allocate_exact_size(GRIP, Sense::hover());
        let id = line.make_persistent_id(("outside-grip", knob.id.as_str()));
        let grip = line.interact(area, id, Sense::drag());
        report_button_accessibility(&grip, self.availability, &format!("Move {}", knob.name));
        grip.dnd_set_drag_payload(Carried(knob.id));
        let color = if grip.hovered() || grip.dragged() {
            self.config.theme.text_primary
        } else {
            self.config.theme.text_secondary
        };
        for column in [-0.5, 0.5] {
            for row in [-1.0, 0.0, 1.0] {
                let dot: Pos2 = area.center() + vec2(column, row) * GRIP_STEP;
                line.painter().circle_filled(dot, GRIP_DOT, color);
            }
        }
        grip.on_hover_text("Drag to change the order");
    }

    /// Имя уходит в документ целиком: по Enter или когда поле оставили. Пустое возвращает прежнее.
    fn name(&self, line: &mut Ui, width: f32, knob: &ListedKnob, edits: &mut Edits) {
        let id = line.make_persistent_id(("outside-name", knob.id.as_str()));
        let kept = line.data(|kept| kept.get_temp::<Typed>(id));
        let Typed(mut typed) = kept.unwrap_or_else(|| Typed(knob.name.clone()));
        let field = TextEdit::singleline(&mut typed)
            .id(id)
            .hint_text(&knob.usual_name)
            .vertical_align(egui::Align::Center);
        let field = line.add_sized(vec2(width, ROW_HEIGHT), field);
        field.widget_info(|| {
            let label = format!("Name of {}", knob.name);
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label)
        });
        if field.has_focus() {
            line.data_mut(|kept| kept.insert_temp(id, Typed(typed)));
            return;
        }
        line.data_mut(|kept| kept.remove::<Typed>(id));
        let is_cancelled = line.input(|input| input.key_pressed(Key::Escape));
        if field.lost_focus() && !is_cancelled && typed.trim() != knob.name {
            let rename = OutsideListEdit::Rename {
                id: knob.id,
                name: typed,
            };
            edits.commands.push(self.command(rename));
        }
    }

    /// Черта показывает, куда встанет строка, которую несут.
    fn receive(&self, ui: &Ui, row: &Response, place: usize, knob: &ListedKnob, edits: &mut Edits) {
        let load = row.dnd_hover_payload::<Carried>();
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let (Some(load), Some(pointer)) = (load, pointer) else {
            return;
        };
        if load.0 == knob.id {
            return;
        }
        let is_above = pointer.y < row.rect.center().y;
        let half = ROW_GAP / 2.0;
        let line = if is_above {
            row.rect.top() - half
        } else {
            row.rect.bottom() + half
        };
        let stroke = Stroke::new(DROP_LINE, self.config.theme.accent);
        ui.painter().hline(row.rect.x_range(), line, stroke);
        if row.dnd_release_payload::<Carried>().is_some() {
            let after = place + usize::from(!is_above);
            let edit = OutsideListEdit::Move {
                id: load.0,
                before: after,
            };
            edits.commands.push(self.command(edit));
        }
    }

    fn hidden_row(&self, ui: &mut Ui, knob: &ListedKnob, edits: &mut Edits) {
        ui.horizontal(|line| {
            line.add_space(GRIP.x + line.spacing().item_spacing.x);
            let text = egui::RichText::new(&knob.name).color(self.config.theme.text_secondary);
            let room = line.available_width() - REMOVE_BUTTON * 2.0;
            line.allocate_ui(vec2(room, ROW_HEIGHT), |name| {
                name.set_width(room);
                name.add(egui::Label::new(text).truncate());
            });
            let show = line.link("Show").leads_to(&["outside_list.show"]);
            report_button_accessibility(&show, self.availability, &format!("Show {}", knob.name));
            if show.clicked() {
                edits
                    .commands
                    .push(self.command(OutsideListEdit::Show(knob.socket)));
            }
        });
    }
}
