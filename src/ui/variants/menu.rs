//! Кнопка с именем показанной ветки и список веток под ней.
//!
//! Пока ветка одна, здесь нет ничего: первую заводят из меню File.
use super::{VariantWish, address_of, name_of};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    state::variants::{Naming, Removing, VariantsView},
    theme::shape::{CONTROL_RADIUS, ICON_BUTTON, SMALL_RADIUS},
    widgets::{
        button::quiet_list_button,
        chrome::draw_focus_ring,
        control::{Availability, ControlState, Selection},
        menu::{menu_row, menu_separator, paint_check},
    },
};
use egui::{
    Align2, FontId, Popup, PopupCloseBehavior, Pos2, Rect, Response, ScrollArea, Sense, Ui, Vec2,
    WidgetInfo, WidgetType,
    text::{LayoutJob, TextWrapping},
};
use protocol::{Variant, VariantId};

const ROW: f32 = 32.0;
const INSET: f32 = 10.0;
const NAME_SIZE: f32 = 12.5;
const COUNT_SIZE: f32 = 12.0;
/// Место под галочку показанной ветки.
const CHECK: f32 = 18.0;
const MORE: &str = "…";

/// Нужна ли кнопка вообще.
pub const fn is_needed(variants: &[Variant]) -> bool {
    variants.len() > 1
}

/// Кнопка в шапке. Отдаёт свой отклик и просьбу, если человек что-то выбрал.
pub fn show(
    ui: &mut Ui,
    config: &AppConfig,
    variants: &[Variant],
    view: &mut VariantsView,
) -> (Response, Option<VariantWish>) {
    let shown = variants.iter().find(|own| own.is_chosen);
    let name = shown.map(name_of).unwrap_or(super::MAIN);
    let layout = &config.layout.variants;
    let label = shortened(ui, name, layout.button_text);
    let mut button = quiet_list_button(ui, &label, config);
    button
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Variant: {name}")));
    if label != name {
        button = button.on_hover_text(name);
    }
    let mut wish = None;
    let menu = Popup::menu(&button).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let opened = menu.show(|ui| {
        ui.set_width(layout.menu_width);
        ui.spacing_mut().item_spacing.y = 2.0;
        // Без нижней границы список помнил бы высоту до того, как в нём раскрыли строку, и прокручивался бы зря.
        let list = ScrollArea::vertical()
            .max_height(layout.menu_height)
            .min_scrolled_height(layout.menu_height);
        list.show(ui, |ui| {
            for (variant, depth) in as_tree(variants) {
                ui.push_id(variant.id.0, |ui| {
                    let whom = [address_of(variant.id)];
                    let asked = deed::about(ui, whom, |ui| {
                        entry(ui, config, (variants, variant, depth), view)
                    });
                    wish = wish.take().or(asked);
                });
            }
        });
        menu_separator(ui, config);
        if menu_row(ui, "New variant from here", config)
            .leads_to(&["variant.make", "variant.choose"])
            .clicked()
        {
            wish = Some(VariantWish::Make(None));
        }
        if wish.is_some() || view.naming.is_some() || view.removing.is_some() {
            ui.close();
        }
    });
    if opened.is_none() {
        view.unfolded = None;
    }
    (button, wish)
}

/// Ветки в порядке их родства: выросшая стоит под той, из которой выросла.
fn as_tree(variants: &[Variant]) -> Vec<(&Variant, usize)> {
    fn grow<'a>(
        parent: Option<VariantId>,
        depth: usize,
        variants: &'a [Variant],
        tree: &mut Vec<(&'a Variant, usize)>,
    ) {
        for variant in variants.iter().filter(|own| own.parent == parent) {
            tree.push((variant, depth));
            grow(Some(variant.id), depth + 1, variants, tree);
        }
    }
    let mut tree = Vec::with_capacity(variants.len());
    grow(None, 0, variants, &mut tree);
    tree
}

/// Строка ветки и её дела, если они раскрыты.
fn entry(
    ui: &mut Ui,
    config: &AppConfig,
    (variants, variant, depth): (&[Variant], &Variant, usize),
    view: &mut VariantsView,
) -> Option<VariantWish> {
    let name = name_of(variant);
    let is_main = variant.parent.is_none();
    // Дети главной стоят вровень с ней, как в списке: отступ говорит о ветке, выросшей из другой ветки.
    let indent = depth.saturating_sub(1) as f32 * config.layout.variants.indent;
    // У главной есть что взять, только когда показана та, что из неё выросла.
    let shown = variants.iter().find(|own| own.is_chosen);
    let feeds_shown = shown.is_some_and(|shown| shown.parent == Some(variant.id));
    let has_deeds = !is_main || feeds_shown;
    let row = row(ui, config, variant, (indent, has_deeds), view);
    let row = row.leads_to(&["variant.choose"]);
    let mut wish = row.clicked().then_some(VariantWish::Show(variant.id));
    if !has_deeds {
        return wish;
    }
    let place = Rect::from_center_size(
        Pos2::new(
            row.rect.right() - ICON_BUTTON / 2.0 - 2.0,
            row.rect.center().y,
        ),
        Vec2::splat(ICON_BUTTON),
    );
    if more_button(ui, config, place, name) {
        let is_open = view.unfolded == Some(variant.id);
        view.unfolded = (!is_open).then_some(variant.id);
        // Щелчок по кнопке — не щелчок по строке под ней.
        wish = None;
    }
    if view.unfolded != Some(variant.id) {
        return wish;
    }
    ui.horizontal(|line| {
        line.add_space(indent + config.layout.variants.indent);
        line.vertical(|deeds| {
            let width = deeds.available_width();
            deeds.set_max_width(width);
            if deed::leading(deeds, &["variant.accept", "variant.choose"], |deeds| {
                deed(deeds, config, "Take changes…")
            }) {
                wish = Some(VariantWish::OpenChanges(variant.id));
            }
            if is_main {
                return;
            }
            if deed::leading(deeds, &["variant.rename"], |deeds| {
                deed(deeds, config, "Rename…")
            }) {
                view.naming = Some(Naming::known(variant.id, variant.revision, name));
            }
            if deed::leading(deeds, &["variant.remove"], |deeds| {
                deed(deeds, config, "Remove…")
            }) {
                view.removing = Some(Removing::of(variant.id));
            }
        });
    });
    wish
}

fn row(
    ui: &mut Ui,
    config: &AppConfig,
    variant: &Variant,
    (indent, has_deeds): (f32, bool),
    view: &VariantsView,
) -> Response {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let state = ControlState::of(
        &response,
        Selection::of(variant.is_chosen),
        Availability::enabled(),
    );
    let fill = match (variant.is_chosen, response.hovered()) {
        (true, _) => Some(theme.surface_selected),
        (false, true) => Some(theme.surface_hover),
        (false, false) => None,
    };
    let painter = ui.painter();
    if let Some(fill) = fill {
        painter.rect_filled(rect, CONTROL_RADIUS, fill);
    }
    let mut right = rect.right() - INSET;
    if has_deeds {
        right = rect.right() - ICON_BUTTON - 6.0;
    }
    if variant.is_chosen {
        let mark = Rect::from_min_max(rect.min, Pos2::new(right + 4.0, rect.bottom()));
        paint_check(ui, mark, config);
        right -= CHECK;
    }
    let count = standing(variant, view);
    if let Some((words, is_news)) = &count {
        let ink = if *is_news {
            theme.accent
        } else {
            theme.text_secondary
        };
        let at = Pos2::new(right, rect.center().y);
        let font = FontId::proportional(COUNT_SIZE);
        let place = painter.text(at, Align2::RIGHT_CENTER, words, font, ink);
        right = place.left() - INSET;
    }
    let name = name_of(variant);
    let left = rect.left() + INSET + indent;
    let is_cut = paint_line(ui, (left, right), rect.center().y, name, theme.text_primary);
    draw_focus_ring(ui, rect, CONTROL_RADIUS, state, config);
    let told = count.map(|(words, _)| format!("{name}, {words}"));
    let told = told.unwrap_or_else(|| name.to_owned());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, variant.is_chosen, &told)
    });
    if is_cut {
        response.on_hover_text(name)
    } else {
        response
    }
}

/// Сколько в ветке непринятого и чужая ли это работа: своей человек уже видел, а чужая — новость.
fn standing(variant: &Variant, view: &VariantsView) -> Option<(String, bool)> {
    let ahead = view.ahead.get(&variant.id).map(|own| own.count);
    let ahead = ahead.filter(|ahead| *ahead > 0)?;
    let is_news = variant.made_by.is_some();
    let word = if is_news { "new" } else { "ahead" };
    Some((format!("{ahead} {word}"), is_news))
}

fn deed(ui: &mut Ui, config: &AppConfig, label: &str) -> bool {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), crate::widgets::menu::ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, SMALL_RADIUS, theme.surface_hover);
    }
    let at = rect.left_center() + Vec2::new(INSET, 0.0);
    let font = FontId::proportional(NAME_SIZE);
    ui.painter()
        .text(at, Align2::LEFT_CENTER, label, font, theme.text_primary);
    draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response.clicked()
}

fn more_button(ui: &Ui, config: &AppConfig, place: Rect, name: &str) -> bool {
    let theme = &config.theme;
    let response = ui.interact(place, ui.id().with("more"), Sense::click());
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    if response.hovered() {
        ui.painter()
            .rect_filled(place, SMALL_RADIUS, theme.surface_pressed);
    }
    let ink = if response.hovered() {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    // Многоточие лежит на нижней линии строки: середину кнопки оно занимает, только если его приподнять.
    let middle = place.center() - Vec2::new(0.0, 4.0);
    let font = FontId::proportional(15.0);
    ui.painter()
        .text(middle, Align2::CENTER_CENTER, MORE, font, ink);
    draw_focus_ring(ui, place, SMALL_RADIUS, state, config);
    let label = format!("More about {name}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    response.clicked()
}

/// Пишет одну строку между `left` и `right`. Отвечает, пришлось ли её обрезать.
pub(super) fn paint_line(
    ui: &Ui,
    (left, right): (f32, f32),
    middle: f32,
    text: &str,
    ink: egui::Color32,
) -> bool {
    let font = FontId::proportional(NAME_SIZE);
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = TextWrapping::truncate_at_width((right - left).max(0.0));
    let line = ui.painter().layout_job(job);
    let is_cut = line.elided;
    let corner = Pos2::new(left, middle - line.size().y / 2.0);
    ui.painter().galley(corner, line, ink);
    is_cut
}

/// Имя, которое умещается в `width`: лишнее закрывает многоточие.
pub fn shortened(ui: &Ui, name: &str, width: f32) -> String {
    let font = FontId::proportional(NAME_SIZE);
    let fits = |text: &str| {
        let ink = ui.visuals().text_color();
        let line = ui
            .painter()
            .layout_no_wrap(text.to_owned(), font.clone(), ink);
        line.size().x <= width
    };
    if fits(name) {
        return name.to_owned();
    }
    let letters: Vec<char> = name.chars().collect();
    let short = |count: usize| {
        let start: String = letters[..count].iter().collect();
        format!("{}{MORE}", start.trim_end())
    };
    let (mut fitting, mut over) = (0, letters.len());
    while over - fitting > 1 {
        let middle = usize::midpoint(fitting, over);
        if fits(&short(middle)) {
            fitting = middle;
        } else {
            over = middle;
        }
    }
    short(fitting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::Revision;

    fn variant(id: u64, parent: Option<u64>) -> Variant {
        Variant {
            id: VariantId(id),
            name: parent.map(|_| format!("Variant {id}")),
            parent: parent.map(VariantId),
            made_by: None,
            is_yours: true,
            revision: Revision(1),
            is_unsaved: None,
            is_chosen: id == 1,
        }
    }

    #[test]
    fn a_branch_stands_under_the_one_it_grew_from() {
        let variants = [
            variant(1, None),
            variant(2, Some(1)),
            variant(3, Some(1)),
            variant(4, Some(2)),
        ];
        let tree: Vec<_> = as_tree(&variants)
            .into_iter()
            .map(|(own, depth)| (own.id.0, depth))
            .collect();
        assert_eq!(tree, [(1, 0), (2, 1), (4, 2), (3, 1)]);
    }

    /// Имя ветки до 128 знаков, а кнопка в шапке узкая.
    #[test]
    fn a_long_name_is_shortened_to_its_place() {
        let mut short = Vec::new();
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            short = ["Main", &"long name ".repeat(12)]
                .map(|name| shortened(ui, name, 90.0))
                .to_vec();
        });
        harness.run();
        drop(harness);
        assert_eq!(short[0], "Main");
        assert!(short[1].ends_with(MORE), "{short:?}");
        assert!(short[1].chars().count() < 20, "{short:?}");
    }
}
