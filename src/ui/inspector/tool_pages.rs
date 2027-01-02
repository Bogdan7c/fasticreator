//! Вкладки инструментов внутри эффекта и выбор одной ручки из нескольких соседних.
//!
//! Что открыто, помнится до закрытия программы и общее для всех таких эффектов: перешёл на другую
//! правку — остался на том же инструменте.
use super::{knob_owner::KnobOwner, knobs::KnobPanel};
use crate::widgets::deed;
use crate::widgets::segmented::{Mark, segmented_with_marks};
use egui::{Context, Ui, Vec2};
use property::{Id, Knob};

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
    let mut open = remembered(ui.ctx(), panel.owner, &knobs).unwrap_or(first);
    let before = open;
    let choices: Vec<_> = pages
        .iter()
        .map(|(name, mark)| (*name, *name, *mark))
        .collect();
    deed::leading(ui, deed::STAYS_HERE, |ui| {
        segmented_with_marks(ui, &choices, &mut open, panel.config)
    });
    ui.add_space(4.0);
    if open != before {
        let kept = page_memory(panel.owner);
        ui.data_mut(|data| data.insert_temp(kept, open.to_owned()));
    }
    let is_open = |knob: &&Knob| knob.page().is_none_or(|page| page == open);
    knobs.into_iter().filter(is_open).collect()
}

/// Ручки собственно открытой вкладки, без тех, что видны на всех.
pub(super) fn shown_page<'a>(context: &Context, owner: KnobOwner<'a>) -> Vec<&'a Knob> {
    let knobs = owner.shown_knobs();
    let first = || knobs.iter().find_map(|knob| knob.page());
    let open = remembered(context, owner, &knobs).or_else(first);
    let is_open = |knob: &&Knob| knob.page() == open;
    knobs.iter().copied().filter(is_open).collect()
}

/// Вкладка, которую открывали последней, если она у эффекта есть.
fn remembered<'a>(context: &Context, owner: KnobOwner<'_>, knobs: &[&'a Knob]) -> Option<&'a str> {
    let kept = page_memory(owner);
    let name = context.data(|data| data.get_temp::<String>(kept))?;
    let mut pages = knobs.iter().filter_map(|knob| knob.page());
    pages.find(|page| *page == name)
}

fn page_memory(owner: KnobOwner<'_>) -> egui::Id {
    egui::Id::new(("tool-page", owner.name()))
}

/// Отметка ручки, которая стоит не на заводском месте.
pub(super) fn mark(panel: &KnobPanel<'_>, knob: &Knob) -> Mark {
    if panel.owner.is_changed(knob) {
        Mark::Changed
    } else {
        Mark::None
    }
}

/// Какая ручка из ряда открыта. `None` — ряд пуст.
pub(super) fn chosen<'a>(context: &Context, knobs: &[&'a Knob]) -> Option<&'a Knob> {
    let first = knobs.first()?;
    let kept = context.data(|data| data.get_temp::<Id>(memory(first)));
    let remembered = knobs.iter().find(|knob| Some(knob.id()) == kept);
    Some(remembered.unwrap_or(first))
}

pub(super) fn choose(context: &Context, knobs: &[&Knob], id: Id) {
    if let Some(first) = knobs.first() {
        context.data_mut(|data| data.insert_temp(memory(first), id));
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
    let open = chosen(ui.ctx(), knobs)?;
    if knobs.len() < 2 {
        return Some(open);
    }
    let choices: Vec<_> = knobs
        .iter()
        .map(|knob| (knob.id(), knob.name(), mark(panel, knob)))
        .collect();
    let mut id = open.id();
    ui.allocate_ui(Vec2::new(width, 0.0), |line| {
        deed::leading(line, deed::STAYS_HERE, |line| {
            segmented_with_marks(line, &choices, &mut id, panel.config)
        });
    });
    if id != open.id() {
        choose(ui.ctx(), knobs, id);
    }
    chosen(ui.ctx(), knobs)
}
