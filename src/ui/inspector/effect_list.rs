//! Список правок клипа: сверху вниз, как они считаются. Ручки показывает только открытая правка.
//!
//! Строка открывается щелчком, перетаскивается, переименовывается двойным щелчком и включается
//! точкой слева. Остальное — в меню правой кнопки.
use super::rows::Edits;
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement},
        effect_name::EffectName,
        effects::{BuiltInEffect, EffectTarget},
        ids::{ClipId, EffectId},
        project::Clip,
    },
    state::effect_choice::ChosenEffect,
    theme::shape::SMALL_RADIUS,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        icons::{IconKind, draw_icon},
        menu::{MENU_WIDTH, menu_row, menu_separator},
        number_field::select_all,
    },
};
use egui::{
    FontId, Id, Key, Popup, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextEdit,
    TextWrapMode, Ui, Vec2, WidgetInfo, WidgetText, WidgetType, vec2,
};

const ROW_HEIGHT: f32 = 26.0;
const ROW_GAP: f32 = 3.0;
const DOT_RADIUS: f32 = 4.0;
/// Место точки. Попадать в неё легче, чем кажется на вид.
const DOT_WIDTH: f32 = 26.0;
const MARK_SIZE: f32 = 14.0;
const NAME_SIZE: f32 = 12.5;
const DROP_LINE: f32 = 2.0;

/// Что список просит у приложения: сам он документ и окно не меняет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectListRequest {
    Choose {
        clip: ClipId,
        effect: ChosenEffect,
    },
    /// Ещё одна коррекция. Она сразу открывается.
    AddCorrection {
        clip: ClipId,
        placement: EffectPlacement,
    },
    OpenLibrary,
}

/// Правка, которую несут мышью.
#[derive(Debug, Clone, Copy)]
struct CarriedEffect {
    clip: ClipId,
    effect: EffectId,
}

/// Имя, которое сейчас набирают прямо в строке.
#[derive(Debug, Clone)]
struct TypedName {
    effect: EffectId,
    text: String,
}

pub(super) struct EffectList<'a> {
    pub(super) config: &'a AppConfig,
    pub(super) clip: &'a Clip,
    pub(super) chosen: Option<ChosenEffect>,
    /// Показывать ли строку коррекции, которой ещё нет.
    pub(super) offers_correction: bool,
    pub(super) availability: Availability,
}

impl EffectList<'_> {
    pub(super) fn show(&self, ui: &mut Ui, edits: &mut Edits) {
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        if self.offers_correction {
            self.offered_row(ui, edits);
        }
        let instances = self.clip.effects().instances();
        for (index, instance) in instances.iter().enumerate() {
            self.row(ui, index, instance, edits);
        }
        ui.spacing_mut().item_spacing.y = spacing;
        ui.add_space(2.0);
        self.add_buttons(ui, edits);
    }

    fn choose(&self, effect: ChosenEffect, edits: &mut Edits) {
        let clip = self.clip.id();
        edits.effect_list = Some(EffectListRequest::Choose { clip, effect });
    }

    fn offered_row(&self, ui: &mut Ui, edits: &mut Edits) {
        let id = ui.make_persistent_id("offered-correction");
        let row = self.background(ui, id, ChosenEffect::Offered);
        let label = EffectKind::from(BuiltInEffect::Correction)
            .label()
            .to_owned();
        let theme = &self.config.theme;
        // Пустое кольцо: правки ещё нет.
        let ring = Stroke::new(1.0, theme.text_disabled);
        ui.painter()
            .circle_stroke(dot_center(row.rect), DOT_RADIUS, ring);
        self.name(ui, row.rect, &label, 0.0, theme.text_secondary);
        self.report(&row, ChosenEffect::Offered, &label);
        if row.clicked() {
            self.choose(ChosenEffect::Offered, edits);
        }
        row.on_hover_text("Move any knob to add it to the clip");
    }

    fn row(&self, ui: &mut Ui, index: usize, instance: &EffectInstance, edits: &mut Edits) {
        let effect = instance.id();
        let id = ui.make_persistent_id(("effect-row", effect.value()));
        let row = self.background(ui, id, ChosenEffect::Placed(effect));
        let theme = &self.config.theme;
        self.switch(ui, id, row.rect, instance, edits);
        if self.typed_name(ui, id, row.rect, effect, edits) {
            return;
        }
        let mut marks = 0.0;
        if !instance.masks().masks().is_empty() {
            let center = row.rect.right_center() - vec2(MARK_SIZE, 0.0);
            let place = Rect::from_center_size(center, Vec2::splat(MARK_SIZE));
            draw_icon(ui.painter(), place, IconKind::Mask, theme.text_secondary);
            marks = MARK_SIZE * 2.0;
        }
        let color = if instance.enabled() {
            theme.text_primary
        } else {
            theme.text_disabled
        };
        let title = instance.title();
        self.name(ui, row.rect, title, marks, color);
        self.report(&row, ChosenEffect::Placed(effect), title);
        // Открывается уже от нажатия: тот, кто потащил строку, видит, что он несёт.
        if row.clicked() || row.drag_started() {
            self.choose(ChosenEffect::Placed(effect), edits);
        }
        if self.availability.is_enabled() {
            if row.double_clicked() {
                self.start_typing(ui, instance);
            }
            self.carry(ui, &row, index, effect, edits);
        }
        self.menu(&row, index, instance, edits);
    }

    /// Для программы чтения с экрана список — выбор одного из нескольких.
    fn report(&self, row: &Response, effect: ChosenEffect, title: &str) {
        let is_chosen = self.chosen == Some(effect);
        row.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, title));
    }

    /// Подложка строки: открытая обведена цветом приложения.
    fn background(&self, ui: &mut Ui, id: Id, effect: ChosenEffect) -> Response {
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let (_, place) = ui.allocate_space(size);
        let row = ui.interact(place, id, Sense::click_and_drag());
        let theme = &self.config.theme;
        let is_chosen = self.chosen == Some(effect);
        let fill = if is_chosen {
            theme.surface_selected
        } else if row.hovered() {
            theme.surface_hover
        } else {
            theme.surface_raised
        };
        ui.painter().rect_filled(place, SMALL_RADIUS, fill);
        if is_chosen {
            let edge = Stroke::new(1.0, theme.accent);
            let inside = StrokeKind::Inside;
            ui.painter().rect_stroke(place, SMALL_RADIUS, edge, inside);
        }
        row
    }

    /// Точка включает и выключает правку, не открывая её.
    fn switch(&self, ui: &Ui, row: Id, place: Rect, instance: &EffectInstance, edits: &mut Edits) {
        let area = Rect::from_min_size(place.min, vec2(DOT_WIDTH, ROW_HEIGHT));
        let dot = ui.interact(area, row.with("switch"), Sense::click());
        let theme = &self.config.theme;
        let enabled = instance.enabled();
        let color = match (enabled, dot.hovered()) {
            (_, true) => theme.accent,
            (true, false) => theme.switch_on,
            (false, false) => theme.switch_off,
        };
        ui.painter()
            .circle_filled(dot_center(place), DOT_RADIUS, color);
        dot.widget_info(|| {
            let label = format!("Enable {}", instance.title());
            WidgetInfo::selected(WidgetType::Checkbox, true, enabled, label)
        });
        if dot.clicked() && self.availability.is_enabled() {
            edits.commands.push(EditorCommand::SetClipEffectEnabled {
                clip: self.clip.id(),
                effect: instance.id(),
                enabled: !enabled,
            });
        }
        let hint = if enabled { "Turn off" } else { "Turn on" };
        dot.on_hover_text(self.availability.reason().unwrap_or(hint));
    }

    fn name(&self, ui: &Ui, place: Rect, text: &str, marks: f32, color: egui::Color32) {
        let width = (place.width() - DOT_WIDTH - marks - 8.0).max(0.0);
        let font = FontId::proportional(NAME_SIZE);
        let truncate = Some(TextWrapMode::Truncate);
        let line = WidgetText::from(text).into_galley(ui, truncate, width, font);
        let top = place.center().y - line.size().y / 2.0;
        let start = Pos2::new(place.left() + DOT_WIDTH, top);
        ui.painter()
            .galley_with_override_text_color(start, line, color);
    }

    /// Перетаскивание: черта показывает, куда встанет правка.
    fn carry(&self, ui: &Ui, row: &Response, index: usize, effect: EffectId, edits: &mut Edits) {
        let clip = self.clip.id();
        row.dnd_set_drag_payload(CarriedEffect { clip, effect });
        let carried = row.dnd_hover_payload::<CarriedEffect>();
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let (Some(carried), Some(pointer)) = (carried, pointer) else {
            return;
        };
        if carried.clip != clip {
            return;
        }
        let place = row.rect;
        let is_above = pointer.y < place.center().y;
        let (line, slot) = if is_above {
            (place.top() - ROW_GAP / 2.0, index)
        } else {
            (place.bottom() + ROW_GAP / 2.0, index + 1)
        };
        let stroke = Stroke::new(DROP_LINE, self.config.theme.accent);
        ui.painter().hline(place.x_range(), line, stroke);
        if row.dnd_release_payload::<CarriedEffect>().is_some() {
            edits.commands.push(EditorCommand::MoveClipEffect {
                clip,
                effect: carried.effect,
                placement: self.slot(slot),
            });
        }
    }

    /// Место перед правкой с номером `index`; за последней — конец списка.
    fn slot(&self, index: usize) -> EffectPlacement {
        let next = self.clip.effects().instances().get(index);
        next.map_or(EffectPlacement::Last, |next| {
            EffectPlacement::Before(next.id())
        })
    }

    fn menu(&self, row: &Response, index: usize, instance: &EffectInstance, edits: &mut Edits) {
        if !self.availability.is_enabled() {
            return;
        }
        let (clip, effect) = (self.clip.id(), instance.id());
        let count = self.clip.effects().instances().len();
        Popup::context_menu(row).show(|menu| {
            menu.set_min_width(MENU_WIDTH);
            menu.spacing_mut().item_spacing.y = 2.0;
            if menu_row(menu, "Rename", self.config).clicked() {
                self.start_typing(menu, instance);
            }
            let earlier = index.checked_sub(1);
            let later = (index + 1 < count).then_some(index + 2);
            for (slot, label) in [(earlier, "Apply earlier"), (later, "Apply later")] {
                let Some(slot) = slot else { continue };
                if menu_row(menu, label, self.config).clicked() {
                    edits.commands.push(EditorCommand::MoveClipEffect {
                        clip,
                        effect,
                        placement: self.slot(slot),
                    });
                }
            }
            menu_separator(menu, self.config);
            if menu_row(menu, "Remove", self.config).clicked() {
                let remove = EditorCommand::RemoveClipEffect { clip, effect };
                edits.commands.push(remove);
            }
        });
    }

    fn typing_key(&self) -> Id {
        Id::new(("effect-name", self.clip.id()))
    }

    fn start_typing(&self, ui: &Ui, instance: &EffectInstance) {
        let typed = TypedName {
            effect: instance.id(),
            text: instance.title().to_owned(),
        };
        ui.data_mut(|kept| kept.insert_temp(self.typing_key(), typed));
    }

    /// Поле имени вместо самой строки. `false` — эту правку не переименовывают.
    fn typed_name(
        &self,
        ui: &mut Ui,
        row: Id,
        place: Rect,
        effect: EffectId,
        edits: &mut Edits,
    ) -> bool {
        let key = self.typing_key();
        let typed = ui.data(|kept| kept.get_temp::<TypedName>(key));
        let Some(mut typed) = typed.filter(|typed| typed.effect == effect) else {
            return false;
        };
        let id = row.with("name");
        let is_new = ui.ctx().memory(|memory| !memory.had_focus_last_frame(id));
        let area = Rect::from_min_max(place.min + vec2(DOT_WIDTH - 4.0, 2.0), place.max);
        let line = TextEdit::singleline(&mut typed.text).id(id);
        let field = ui.put(area, line.font(FontId::proportional(NAME_SIZE)));
        field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Correction name"));
        if field.lost_focus() {
            ui.data_mut(|kept| kept.remove::<TypedName>(key));
            let is_cancelled = ui.input(|input| input.key_pressed(Key::Escape));
            if !is_cancelled && self.availability.is_enabled() {
                edits.commands.push(self.rename(effect, &typed.text));
            }
            return true;
        }
        if is_new {
            field.request_focus();
            // Набранное сразу заменяет прежнее имя.
            select_all(ui, id, &typed.text);
        }
        ui.data_mut(|kept| kept.insert_temp(key, typed));
        true
    }

    /// Пустое поле или прежнее имя эффекта возвращают правке имя эффекта.
    fn rename(&self, effect: EffectId, typed: &str) -> EditorCommand {
        let instance = self.clip.effects().instance(effect);
        let label = instance.map(|instance| instance.kind().label());
        EditorCommand::RenameClipEffect {
            clip: self.clip.id(),
            effect,
            name: EffectName::new(typed).filter(|name| Some(name.as_str()) != label),
        }
    }

    fn add_buttons(&self, ui: &mut Ui, edits: &mut Edits) {
        let clip = self.clip.id();
        let plus = Some(IconKind::Plus);
        let look = ButtonLook::Raised;
        ui.horizontal(|row| {
            // Коррекция правит картинку, у звука её нет.
            if self.clip.accepts_effects_on(EffectTarget::Picture) {
                let correction = labelled_button(
                    row,
                    plus,
                    "Correction",
                    look,
                    self.availability,
                    self.config,
                );
                if correction.clicked() {
                    let placement = self.after_chosen();
                    edits.effect_list = Some(EffectListRequest::AddCorrection { clip, placement });
                }
            }
            let effect = labelled_button(row, plus, "Effect", look, self.availability, self.config);
            if effect.clicked() {
                edits.effect_list = Some(EffectListRequest::OpenLibrary);
            }
        });
    }

    /// Новая коррекция встаёт сразу за открытой правкой.
    fn after_chosen(&self) -> EffectPlacement {
        let instances = self.clip.effects().instances();
        let chosen = instances
            .iter()
            .position(|instance| self.chosen == Some(ChosenEffect::Placed(instance.id())));
        self.slot(chosen.map_or(0, |index| index + 1))
    }
}

fn dot_center(row: Rect) -> Pos2 {
    row.left_center() + vec2(DOT_WIDTH / 2.0, 0.0)
}
