//! Строки свойств титра. Правка действует на все выделенные титры.
use super::super::{
    color_button::{Alpha, color_button},
    keys::keyframe_controls,
    rows::{
        DragLifecycle, Edits, Home, NumberRowSpec, RIGHT_MARGIN, TypedRange, key_slot,
        label_column, number_row, reset_beside,
    },
    selection_view::{InspectorSelection, PropertyValue},
};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        keyframe::KeyframeParameter,
        text::{
            PART_SIZE_LIMITS, PartStyle, TextAlignment, TextColor, TextEdit, TextInk, TextMotion,
            TextParameter, TextRange, TextStyle, TextUnitLabel,
        },
    },
    widgets::{
        chrome::SliderScale,
        control::Availability,
        segmented::{self, segmented},
    },
};
use egui::{Align, Color32, Layout, Rect, Ui, Vec2};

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
    pub(super) edits: &'a mut Edits,
}

impl TitleRows<'_, '_> {
    /// Одна и та же правка каждому титру.
    pub(super) fn apply(&mut self, edit: TextEdit) {
        let command = self.selection.edit_titles(|_| Some(edit.clone()));
        self.edits.commands.extend(command);
    }

    /// Несколько правок одной записью истории.
    pub(super) fn apply_all(&mut self, edits: &[TextEdit]) {
        let commands: Vec<_> = edits
            .iter()
            .filter_map(|edit| self.selection.edit_titles(|_| Some(edit.clone())))
            .collect();
        self.edits.commands.push(EditorCommand::Group(commands));
    }

    /// Меняет анимацию каждого титра; незатронутые титры правки не получают.
    pub(super) fn change_motion(&mut self, change: &dyn Fn(&mut TextMotion)) {
        let command = self.selection.edit_titles(|title| {
            let mut motion = *title.motion();
            change(&mut motion);
            (motion != *title.motion()).then_some(TextEdit::Motion(Box::new(motion)))
        });
        self.edits.commands.extend(command);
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
        let row = number_row(ui, self.config, spec, shown, self.availability, drag);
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
        if let (Some(color), _) = self.color_row(ui, "Color", color) {
            self.apply(TextEdit::PartColor { range, color });
        }
    }

    /// Ползунок с числом и ключами. `label` короче общей подписи ручки: раздел уже назван.
    pub(super) fn knob(&mut self, ui: &mut Ui, parameter: TextParameter, label: &'static str) {
        let shown = self.selection.title_style(|style| parameter.read(style));
        let spec = NumberRowSpec {
            label,
            id_salt: parameter.key(),
            range: slider_range(parameter),
            typed: TypedRange::AsSlider,
            suffix: match parameter.unit() {
                // Кегль без единицы: рядом с ним стоит подпись «Font size».
                TextUnitLabel::Pixels => "",
                TextUnitLabel::Percent => "%",
                TextUnitLabel::Degrees => "°",
            },
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
            home: Home::At(parameter.read(&self.usual)),
        };
        let row = number_row(
            ui,
            self.config,
            spec,
            shown,
            self.availability,
            &mut self.edits.drag,
        );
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
        let (mut picked, slot) = self.color_row(ui, label, color);
        if shown.single() != Some(&usual)
            && reset_beside(ui, self.config, slot, label, self.availability)
        {
            picked = Some(usual);
        }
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
            self.apply(TextEdit::Align(alignment));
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
        // Строка сразу нужной высоты: подпись встаёт по середине переключателя.
        let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
            label_column(row, label, self.config);
            // Правый край вровень с числовыми полями.
            let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
            row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
                if !self.availability.is_enabled() {
                    place.disable();
                }
                // При разных значениях не выбрано ничего.
                let options: Vec<_> = choices
                    .iter()
                    .map(|(value, label)| (Some(*value), *label))
                    .collect();
                let mut chosen = current;
                segmented(place, &options, &mut chosen, self.config);
                chosen.filter(|_| chosen != current)
            })
            .inner
        })
        .inner
    }
}

/// Документ разрешает гораздо больше, чем удобно водить ползунком.
fn slider_range(parameter: TextParameter) -> std::ops::RangeInclusive<f32> {
    let (least, most) = parameter.limits();
    match parameter {
        TextParameter::Size => 8.0..=400.0,
        TextParameter::GradientAngle | TextParameter::ShadowAngle => -180.0..=180.0,
        TextParameter::LetterSpacing | TextParameter::Blur => least..=100.0,
        TextParameter::LineSpacing => least..=200.0,
        _ => least..=most.min(100.0),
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
