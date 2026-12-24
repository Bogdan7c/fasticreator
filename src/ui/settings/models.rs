//! Выбор нейросети: какими бывают, чем хороши и что разрешает их лицензия.
use super::rows::{hint, row, wide};
use crate::{config::AppConfig, ui::notices, widgets::segmented::segmented};
use egui::Ui;
use model_store::Model;

/// Ширина переключателя на одну сеть: в неё входит самое длинное имя каталога.
const MODEL_WIDTH: f32 = 170.0;

/// Ряд с выбором. `chosen` — имя модели из настроек, `None` — первая в списке. Пока выбирать не из чего, ряда нет.
pub(super) fn model_choice(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    models: &[Model],
    chosen: &mut Option<String>,
) {
    if models.len() < 2 {
        return;
    }
    // Имени из чужой версии программы в каталоге может не быть: тогда работает первая модель.
    let known = |name: &String| models.iter().position(|model| model.id == *name);
    let current = chosen.as_ref().and_then(known).unwrap_or(0);
    let mut picked = current;
    row(ui, config, label, |knob| {
        wide(knob, MODEL_WIDTH * models.len() as f32, |knob| {
            let names = models.iter().map(|model| model.name.as_str());
            let choices: Vec<_> = names.enumerate().collect();
            segmented(knob, &choices, &mut picked, config);
        });
    });
    hint(ui, config, &notices::model_terms(&models[picked]));
    if picked != current {
        *chosen = (picked != 0).then(|| models[picked].id.clone());
    }
}
