//! Список в низком окне: одна строка с открытой правкой. Щелчок разворачивает его целиком.
use super::{EffectList, row::DOT_WIDTH, row::MARK_SIZE};
use crate::{
    model::{creative::EffectKind, effects::BuiltInEffect},
    state::effect_choice::ChosenEffect,
    ui::inspector::rows::Edits,
};
use egui::{
    Id, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType, collapsing_header::paint_default_icon, vec2,
};

/// Развёрнут ли список: одно на все клипы и помнится до закрытия программы.
fn memory() -> Id {
    Id::new("effect-list-unfolded")
}

impl EffectList<'_> {
    pub(super) fn show_folded(&self, ui: &mut Ui, edits: &mut Edits) {
        let was_open = ui.data(|data| data.get_temp::<bool>(memory()).unwrap_or(false));
        let mut is_open = was_open;
        if self.fold_row(ui, was_open) {
            is_open = !was_open;
        }
        if was_open {
            self.show_whole(ui, edits);
        }
        // Правку выбрали или добавили — дальше нужны её ручки, а не список.
        if edits.effect_list.is_some() {
            is_open = false;
        }
        ui.data_mut(|data| data.insert_temp(memory(), is_open));
    }

    /// `true` — по строке щёлкнули.
    fn fold_row(&self, ui: &mut Ui, is_open: bool) -> bool {
        let row = self.background(ui, memory().with("row"), false);
        let place = row.rect.left_center() + vec2(DOT_WIDTH / 2.0, 0.0);
        let arrow = Rect::from_center_size(place, Vec2::splat(MARK_SIZE * 0.7));
        let arrow = ui.interact(arrow, row.id.with("arrow"), Sense::hover());
        paint_default_icon(ui, if is_open { 1.0 } else { 0.0 }, &arrow);

        let instances = self.clips.clip.effects().instances();
        let offered = usize::from(self.offers_correction);
        let place = match self.chosen {
            Some(ChosenEffect::Placed(effect)) => instances
                .iter()
                .position(|item| item.id() == effect)
                .map(|index| (index + offered, instances[index].title().to_owned())),
            Some(ChosenEffect::Offered) => {
                let correction = EffectKind::from(BuiltInEffect::Correction);
                Some((0, correction.label().to_owned()))
            }
            None => None,
        };
        let count = instances.len() + offered;
        let (note, title) = match place {
            Some((index, title)) if !is_open => (format!("{} of {count}", index + 1), title),
            _ => (count.to_string(), "Corrections and effects".to_owned()),
        };
        let marks = if count > 1 {
            self.note(ui, row.rect, &note)
        } else {
            0.0
        };
        let ink = self.config.theme.text_primary;
        self.name(ui, row.rect, &title, marks, ink);
        row.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, true, is_open, "Corrections and effects")
        });
        let is_clicked = row.clicked();
        row.on_hover_text("Show all corrections and effects of the clip");
        is_clicked
    }
}
