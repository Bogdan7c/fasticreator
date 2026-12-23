//! Вкладки инструментов внутри эффекта и выбор одной ручки из нескольких соседних.
//!
//! Что открыто, помнится до закрытия программы и общее для всех таких эффектов: перешёл на другую
//! правку — остался на том же инструменте.
use super::knobs::KnobPanel;
use crate::widgets::segmented::{Mark, segmented_with_marks};
use effect_catalog::{Id, Knob};
use egui::{Ui, Vec2};

/// Ручки открытой вкладки и те, что видны на всех. У эффекта без вкладок это все ручки.
pub(super) fn open_page<'a>(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knobs: Vec<&'a Knob>,
) -> Vec<&'a Knob> {
    let mut pages: Vec<(&str, Mark)> = Vec::new();
    for knob in &knobs {
        let Some(page) = knob.page() else {
            continue;
        };
        let mark = mark(panel, knob);
        match pages.iter_mut().find(|(name, _)| *name == page) {
            Some((_, whole)) if mark == Mark::Changed => *whole = mark,
            Some(_) => {}
            None => pages.push((page, mark)),
        }
    }
    let Some((first, _)) = pages.first() else {
        return knobs;
    };
    let effect = panel.owner.kind().settings();
    let effect = effect.map(|settings| settings.effect().id());
    let kept = egui::Id::new(("tool-page", effect));
    let remembered = ui.data(|data| data.get_temp::<String>(kept));
    let known = pages.iter().map(|(name, _)| *name);
    let mut open = known
        .into_iter()
        .find(|name| Some(*name) == remembered.as_deref())
        .unwrap_or(first);
    let before = open;
    let choices: Vec<_> = pages
        .iter()
        .map(|(name, mark)| (*name, *name, *mark))
        .collect();
    segmented_with_marks(ui, &choices, &mut open, panel.config);
    ui.add_space(4.0);
    if open != before {
        ui.data_mut(|data| data.insert_temp(kept, open.to_owned()));
    }
    let is_open = |knob: &&Knob| knob.page().is_none_or(|page| page == open);
    knobs.into_iter().filter(is_open).collect()
}

/// Отметка ручки, которая стоит не на заводском месте.
pub(super) fn mark(panel: &KnobPanel<'_>, knob: &Knob) -> Mark {
    match panel.owner.value(knob.id()) {
        Some(value) if value != knob.default() => Mark::Changed,
        _ => Mark::None,
    }
}

/// Какая ручка из ряда открыта. `None` — ряд пуст.
pub(super) fn chosen<'a>(ui: &Ui, knobs: &[&'a Knob]) -> Option<&'a Knob> {
    let first = knobs.first()?;
    let kept = ui.data(|data| data.get_temp::<Id>(memory(first)));
    let remembered = knobs.iter().find(|knob| Some(knob.id()) == kept);
    Some(remembered.unwrap_or(first))
}

pub(super) fn choose(ui: &Ui, knobs: &[&Knob], id: Id) {
    if let Some(first) = knobs.first() {
        ui.data_mut(|data| data.insert_temp(memory(first), id));
    }
}

/// Ряд называется по своей первой ручке.
fn memory(first: &Knob) -> egui::Id {
    egui::Id::new(("chosen-knob", first.id().as_str()))
}

/// Переключатель ручек ряда по их названиям. Отдаёт открытую.
pub(super) fn switch<'a>(
    ui: &mut Ui,
    panel: &KnobPanel<'_>,
    knobs: &[&'a Knob],
    width: f32,
) -> Option<&'a Knob> {
    let open = chosen(ui, knobs)?;
    if knobs.len() < 2 {
        return Some(open);
    }
    let choices: Vec<_> = knobs
        .iter()
        .map(|knob| (knob.id(), knob.name(), mark(panel, knob)))
        .collect();
    let mut id = open.id();
    ui.allocate_ui(Vec2::new(width, 0.0), |line| {
        segmented_with_marks(line, &choices, &mut id, panel.config);
    });
    if id != open.id() {
        choose(ui, knobs, id);
    }
    chosen(ui, knobs)
}
