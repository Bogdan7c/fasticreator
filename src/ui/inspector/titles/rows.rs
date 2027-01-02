//! Строки свойств титра. Правка действует на все выделенные титры.
use super::super::columns::label_width;
use super::super::{
    color_button::{Alpha, color_button},
    keys::keyframe_controls,
    lead,
    place::spot_grid,
    rows::{
        DragLifecycle, Edits, Home, NumberRowSpec, TypedRange, choice_row, combo_row, key_slot,
        label_column, number_row, reset_beside,
    },
    selection_view::{InspectorSelection, PropertyValue},
};
use crate::widgets::deed::{self, Onward};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    engine::titles::letters_shift,
    model::{
        keyframe::KeyframeParameter,
        project::Clip,
        text::{
            Overflow, PART_SIZE_LIMITS, PartStyle, TextAlignment, TextColor, TextEdit, TextInk,
            TextLayer, TextParameter, TextRange, TextStyle,
        },
    },
    widgets::{
        chrome::SliderScale,
        control::Availability,
        menu::{MENU_WIDTH, menu_marked_row},
    },
};
use egui::{Color32, Rect, Sense, Ui, Vec2};

/// Размер выделенных букв, при котором они не отличаются от остальных.
const SAME_SIZE: f32 = 100.0;

/// Всё, что нужно каждой строке.
pub(super) struct TitleRows<'a, 'project> {
    pub(super) config: &'a AppConfig,
    pub(super) selection: &'a InspectorSelection<'project>,
    pub(super) availability: Availability,
    /// Стиль нового титра в этом проекте: к нему возвращает сброс.
    pub(super) usual: TextStyle,
    /// Выделенные буквы единственного титра: шрифт, размер и цвет достаются только им.
    pub(super) part: Option<TextRange>,
    /// Правка вида достанется всем субтитрам из речи, а не одному выделенному титру.
    pub(super) is_for_all_captions: bool,
    pub(super) edits: &'a mut Edits,
}

impl TitleRows<'_, '_> {
    /// Имена языка, которыми правит ручка вида. У субтитров из речи вид общий, и правят его другим именем.
    pub(super) const fn led(&self, own: &'static [&'static str]) -> &'static [&'static str] {
        if self.is_for_all_captions {
            &["captions.edit"]
        } else {
            own
        }
    }

    /// То же для правки раскладки: вид у субтитров общий, а на месте удерживают каждый.
    pub(super) const fn led_in_place(
        &self,
        own: &'static [&'static str],
    ) -> &'static [&'static str] {
        if self.is_for_all_captions {
            &["captions.edit", "clip.hold_in_place"]
        } else {
            own
        }
    }

    /// Шрифт меняют всему титру или только выделенным буквам.
    pub(super) const fn led_font(&self) -> &'static [&'static str] {
        if self.part.is_some() {
            &["title.set_part_font"]
        } else {
            self.led(&["title.set_font"])
        }
    }

    /// Одна и та же правка каждому титру.
    pub(super) fn apply(&mut self, edit: TextEdit) {
        let command = self.selection.edit_titles(|_| Some(edit.clone()));
        self.edits.commands.extend(command);
    }

    /// Правка раскладки: меняется то, как строки стоят друг к другу и куда текст будет расти, а сам он
    /// на экране остаётся на месте.
    pub(super) fn apply_in_place(&mut self, edit: TextEdit) {
        let frame = self.selection.document().settings().frame_size();
        let playhead = self.selection.playhead();
        let commands = self.selection.clips().flat_map(|clip| {
            let by = letters_shift(clip, playhead, frame, edit.clone());
            let clip = clip.id();
            let edit = edit.clone();
            [
                EditorCommand::EditClipText { clip, edit },
                EditorCommand::HoldClipInPlace { clip, by },
            ]
        });
        let commands = commands.collect();
        self.edits.commands.push(EditorCommand::Group(commands));
    }

    /// Несколько правок одной записью истории.
    pub(super) fn apply_all(&mut self, edits: &[TextEdit]) {
        let commands: Vec<_> = edits
            .iter()
            .filter_map(|edit| self.selection.edit_titles(|_| Some(edit.clone())))
            .collect();
        self.edits.commands.push(EditorCommand::Group(commands));
    }

    /// Вид первой из выделенных букв.
    fn part_style(&self) -> Option<PartStyle> {
        let part = self.part.as_ref()?;
        let title = self.selection.single_clip()?.text_presentation()?;
        Some(title.parts().style_at(part.start))
    }

    /// Размер выделенных букв относительно остальных.
    pub(super) fn part_size(&mut self, ui: &mut Ui) {
        let (Some(range), Some(style)) = (self.part.clone(), self.part_style()) else {
            return;
        };
        let (least, most) = PART_SIZE_LIMITS;
        let spec = NumberRowSpec {
            label: "Size",
            id_salt: "part-size",
            range: least..=most,
            typed: TypedRange::AsSlider,
            suffix: "%",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Logarithmic,
            home: Home::At(SAME_SIZE),
        };
        let shown = PropertyValue::Single(style.size.unwrap_or(SAME_SIZE));
        let drag = &mut self.edits.drag;
        let row = deed::leading(ui, &["title.set_part_size"], |ui| {
            number_row(ui, self.config, spec, shown, self.availability, drag)
        });
        if let Some(percent) = row.value {
            self.apply(TextEdit::PartSize { range, percent });
        }
    }

    pub(super) fn part_color(&mut self, ui: &mut Ui) {
        let (Some(range), Some(style)) = (self.part.clone(), self.part_style()) else {
            return;
        };
        let common = self.selection.title_style(|style| style.look.color);
        let color = style.color.or(common.single().copied());
        let color = color.unwrap_or(TextColor::WHITE);
        if let (Some(color), _) = deed::leading(ui, &["title.set_part_color"], |ui| {
            self.color_row(ui, "Color", color)
        }) {
            self.apply(TextEdit::PartColor { range, color });
        }
    }

    /// Ползунок с числом и ключами. `label` короче общей подписи ручки: раздел уже назван.
    pub(super) fn knob(&mut self, ui: &mut Ui, parameter: TextParameter, label: &'static str) {
        let shown = self.selection.title_style(|style| parameter.read(style));
        let described = parameter.described();
        let home = Home::At(parameter.read(&self.usual));
        let mut spec = NumberRowSpec {
            label,
            ..NumberRowSpec::of(described, home)
        };
        if parameter == TextParameter::Size {
            // Кегль без единицы: рядом с ним стоит подпись «Font size».
            spec.suffix = "";
        }
        let led = KeyframeParameter::Text(parameter);
        let row = deed::leading(ui, self.led(&["title.set", "key.set"]), |ui| {
            number_row(
                ui,
                self.config,
                spec,
                shown,
                lead::availability(self.selection, led, self.availability),
                &mut self.edits.drag,
            )
        });
        if let Some(value) = row.value {
            let command = self.selection.set_title_knob(parameter, value);
            self.edits.commands.extend(command);
        }
        keyframe_controls(
            ui,
            self.config,
            self.selection,
            KeyframeParameter::Text(parameter),
            row.key_slot,
            self.availability,
            self.edits,
        );
    }

    pub(super) fn color(&mut self, ui: &mut Ui, ink: TextInk, label: &'static str) {
        let shown = self.selection.title_style(|style| style.look.ink(ink));
        let color = shown.single().copied().unwrap_or(TextColor::WHITE);
        let usual = self.usual.look.ink(ink);
        let onward = Onward::from_here(ui);
        let (mut picked, slot) = deed::leading(ui, self.led(&["title.set_color"]), |ui| {
            self.color_row(ui, label, color)
        });
        if shown.single() != Some(&usual)
            && deed::leading(ui, self.led(&["title.set_color"]), |ui| {
                reset_beside(ui, self.config, slot, label, self.availability)
            })
        {
            picked = Some(usual);
        }
        onward.belongs_to(ui, [word_of(ink)]);
        if let Some(color) = picked {
            self.apply(TextEdit::Ink { ink, color });
        }
    }

    /// Отдаёт новый цвет и место, где у числовых строк стоит ромбик.
    fn color_row(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        color: TextColor,
    ) -> (Option<TextColor>, Rect) {
        let right = ui.max_rect().right();
        let line = ui.horizontal(|row| {
            label_column(row, label, self.config);
            text_color_button(row, label, color, self.availability, &mut self.edits.drag)
        });
        (line.inner, key_slot(right, line.response.rect.center().y))
    }

    pub(super) fn alignment(&mut self, ui: &mut Ui) {
        let shown = self.selection.title_style(|style| style.format.alignment);
        let before = shown.single().copied();
        let choices = [
            (TextAlignment::Left, "Left"),
            (TextAlignment::Center, "Center"),
            (TextAlignment::Right, "Right"),
        ];
        let chosen = self.choice(ui, "Alignment", &choices, before);
        if let Some(alignment) = chosen {
            self.apply_in_place(TextEdit::Align(alignment));
        }
    }

    /// Место для строк: предел ширины и что будет с текстом, который в него не влез. Лишнего не видно:
    /// у переноса нет предела размера, а свободной строке не нужна и ширина.
    pub(super) fn room(&mut self, ui: &mut Ui) {
        let shown = self.selection.title_style(|style| style.room.overflow);
        let before = shown.single().copied();
        let choices = [
            (Overflow::Wrap, "Wrap"),
            (Overflow::Shrink, "Shrink"),
            (Overflow::Free, "Let it be"),
        ];
        if before != Some(Overflow::Free) {
            self.knob(ui, TextParameter::Longest, "Longest line");
        }
        let overflow = deed::leading(ui, self.led(&["title.set_overflow"]), |ui| {
            self.choice(ui, "If longer", &choices, before)
        });
        if let Some(overflow) = overflow {
            self.apply(TextEdit::Overflow(overflow));
        }
        self.hold(ui);
        if before == Some(Overflow::Shrink) {
            self.knob(ui, TextParameter::Smallest, "Not below");
            self.knob(ui, TextParameter::MostLines, "Lines to fill");
        }
    }

    /// За какой край держится текст. Субтитры стоят у нижнего края кадра, держать их не за что.
    fn hold(&mut self, ui: &mut Ui) {
        if self.selection.clips().any(Clip::is_caption) {
            return;
        }
        let shown = self.selection.title_style(|style| style.room.hold);
        let current = shown.single().copied();
        let label = match current {
            Some(Some(spot)) => spot.label(),
            Some(None) => "Auto",
            None => "Mixed",
        };
        let mut chosen = None;
        let row = deed::leading(
            ui,
            self.led_in_place(&["title.hold_at", "clip.hold_in_place"]),
            |ui| {
                combo_row(
                    ui,
                    self.config,
                    "Holds to",
                    label,
                    self.availability,
                    |menu| {
                        menu.set_min_width(MENU_WIDTH);
                        let is_auto = current == Some(None);
                        if menu_marked_row(menu, "Auto: by alignment", is_auto, self.config)
                            .clicked()
                        {
                            chosen = Some(None);
                        }
                        if let Some(spot) = spot_grid(menu, self.config, "Hold", current.flatten())
                        {
                            chosen = Some(Some(spot));
                        }
                        if chosen.is_some() {
                            menu.close();
                        }
                    },
                )
            },
        );
        let width = label_width(ui, ui.available_width(), self.config);
        let place = Rect::from_min_size(row.min, Vec2::new(width, row.height()));
        ui.interact(place, ui.make_persistent_id("hold-about"), Sense::hover())
            .on_hover_text("This point stays where it is when the text gets longer or shorter");
        if let Some(spot) = chosen.filter(|spot| current != Some(*spot)) {
            self.apply_in_place(TextEdit::Hold(spot));
        }
    }

    /// Строка с переключателем. Отдаёт новый выбор.
    pub(super) fn choice<T: Copy + PartialEq>(
        &self,
        ui: &mut Ui,
        label: &str,
        choices: &[(T, &'static str)],
        current: Option<T>,
    ) -> Option<T> {
        choice_row(ui, self.config, self.availability, label, choices, current)
    }
}

/// Кнопка с палитрой для цвета титра.
pub(super) fn text_color_button(
    ui: &mut Ui,
    label: &str,
    color: TextColor,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> Option<TextColor> {
    let shown =
        Color32::from_rgba_unmultiplied(color.red(), color.green(), color.blue(), color.alpha());
    // Сложение цветов (`Additive`) титру не подходит: у него обычная непрозрачность.
    let picked = color_button(ui, label, shown, Alpha::OnlyBlend, availability, drag)?;
    let [red, green, blue, alpha] = picked.to_srgba_unmultiplied();
    Some(TextColor::rgba(red, green, blue, alpha))
}

/// Как краску зовёт язык: у слоёв и у самих букв подпись одна — «Color».
const fn word_of(ink: TextInk) -> &'static str {
    match ink {
        TextInk::Fill => "fill",
        TextInk::Layer(layer) => match layer {
            TextLayer::Gradient => "gradient",
            TextLayer::Outline => "outline",
            TextLayer::Glow => "glow",
            TextLayer::Shadow => "shadow",
            TextLayer::Plate => "plate",
            TextLayer::Spoken => "spoken",
        },
    }
}
