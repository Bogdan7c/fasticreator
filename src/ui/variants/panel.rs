//! Панель «Take changes from “…”»: что поменяли в ветке, по объектам, с галочкой у каждой перемены.
//!
//! Панель стоит на месте инспектора. Строки приходят готовыми, а здесь их рисуют и помнят выбор человека ([`Taking`]).
use super::{VariantWish, changes, dispute};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    state::variants::{ChangeRow, ChangedObject, Company, Comparison, Reading, Spot, Taking, Tick},
    theme::{
        fonts,
        shape::{SMALL_ICON, SMALL_RADIUS},
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::{IconButtonSpec, draw_focus_ring, icon_button_with},
        control::{Availability, ControlState, ControlStyle, Selection, allocate_control},
        icons::IconKind,
        tick::tick,
        timeline_icons::{TimelineIconKind, draw_timeline_icon},
    },
    workspace::VariantSettings,
};
use egui::{
    Align, CursorIcon, FontId, Frame, Label, Layout, Margin, Panel, Rect, RichText, ScrollArea,
    Sense, TextFormat, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    text::{LayoutJob, TextWrapping},
};
use std::sync::Arc;

const PADDING: i8 = 16;
const TITLE: f32 = 14.5;
const TEXT: f32 = 12.5;
const ICON: f32 = 24.0;
const GAP: f32 = 8.0;

const ABOUT: &str = "Click a change to see it. The variant stays as it is.";
const LEGEND: &str =
    "On the timeline: orange is changed, dashed is removed, red is changed in both.";
const PEEK: &str = "Show this variant in the player: hold to look, click to keep it on";

pub fn show(
    ui: &mut Ui,
    config: &AppConfig,
    settings: VariantSettings,
    taking: &mut Taking,
) -> Vec<VariantWish> {
    let mut wishes = Vec::new();
    let frame = Frame::new().inner_margin(Margin::same(PADDING));
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(GAP, 0.0);
        header(ui, config, taking, &mut wishes);
        let foot = Panel::bottom("variant_changes_foot")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new());
        // Низ рисуется раньше списка: список занимает то, что осталось.
        let to_dispute = foot
            .show(ui, |ui| footer(ui, config, taking, &mut wishes))
            .inner;
        let Some(comparison) = taking.comparison().cloned() else {
            let words = match &taking.reading {
                Reading::Failed(why) => why.as_str(),
                Reading::Counting | Reading::Ready(_) => "Comparing…",
            };
            quiet(ui, config, words);
            return;
        };
        if comparison.count() == 0 {
            quiet(
                ui,
                config,
                "Nothing to take: this variant has no changes of its own.",
            );
            return;
        }
        let list = ScrollArea::vertical().auto_shrink([false, false]);
        list.id_salt("variant_changes").show(ui, |ui| {
            objects(ui, config, settings, (taking, &comparison), &mut wishes);
            let mut scroll = to_dispute;
            for (number, one) in comparison.disputes.iter().enumerate() {
                let is_open = taking.verdict(one).is_none();
                let card = ui.push_id(("dispute", number), |ui| {
                    dispute::show(ui, config, taking, one, &mut wishes)
                });
                if scroll == ScrollTo::Undecided && is_open {
                    ui.scroll_to_rect(card.response.rect, Some(Align::Center));
                    scroll = ScrollTo::Nowhere;
                }
                ui.add_space(GAP);
            }
            if !comparison.marks.is_empty() {
                ui.add_space(GAP);
                quiet(ui, config, LEGEND);
            }
        });
    });
    wishes
}

fn quiet(ui: &mut Ui, config: &AppConfig, words: &str) {
    let words = RichText::new(words)
        .size(TEXT)
        .color(config.theme.text_secondary);
    ui.add(Label::new(words).wrap());
}

/// Сколько строк займёт заголовок, если панель узкая: важнее всего в нём имя, а оно в конце.
const TITLE_ROWS: usize = 2;

fn header(ui: &mut Ui, config: &AppConfig, taking: &mut Taking, wishes: &mut Vec<VariantWish>) {
    let theme = &config.theme;
    let whole = format!("Take changes from “{}”", taking.from_name);
    let format = fonts::strong_format(TITLE, theme.text_primary);
    let mut job = LayoutJob::single_section(whole.clone(), format);
    let buttons = 2.0 * (ICON + GAP);
    job.wrap = TextWrapping {
        max_width: (ui.available_width() - buttons).max(0.0),
        max_rows: TITLE_ROWS,
        ..TextWrapping::default()
    };
    let title = ui.painter().layout_job(job);
    let size = Vec2::new(ui.available_width(), title.size().y.max(ICON));
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Min), |line| {
        let close = IconButtonSpec {
            size: ICON,
            kind: IconKind::Close,
            color: theme.text_secondary,
            selection: Selection::Normal,
            tooltip: "Close the changes",
        };
        if icon_button_with(line, close, Availability::enabled(), config).clicked() {
            wishes.push(VariantWish::CloseChanges);
        }
        eye(line, config, taking);
        line.with_layout(Layout::left_to_right(Align::Center), |rest| {
            let is_cut = title.elided;
            let told = rest.add(Label::new(title).selectable(false));
            told.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &whole));
            if is_cut {
                told.on_hover_text(&whole);
            }
        });
    });
    ui.add_space(4.0);
    quiet(ui, config, ABOUT);
    ui.add_space(12.0);
}

/// Глаз: пока его держат, плеер показывает ветку. Короткий щелчок оставляет показ включённым до следующего.
fn eye(ui: &mut Ui, config: &AppConfig, taking: &mut Taking) {
    let theme = &config.theme;
    let ready = Availability::enabled();
    let response = allocate_control(ui, Vec2::splat(ICON), Sense::click(), ready);
    if response.clicked() {
        taking.peek.is_left_on = !taking.peek.is_left_on;
    }
    taking.peek.is_held = response.is_pointer_button_down_on();
    let is_on = Selection::of(taking.is_peeking());
    let state = ControlState::of(&response, is_on, ready);
    let style = ControlStyle::tool(theme);
    let rect = response.rect;
    ui.painter()
        .rect_filled(rect, SMALL_RADIUS, style.fill(state));
    let square = Rect::from_center_size(rect.center(), Vec2::splat(SMALL_ICON));
    let ink = style.text(state);
    draw_timeline_icon(ui.painter(), square, TimelineIconKind::Eye, ink);
    draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
    response.widget_info(|| {
        let is_left_on = taking.peek.is_left_on;
        WidgetInfo::selected(WidgetType::Checkbox, true, is_left_on, PEEK)
    });
    response.on_hover_text(PEEK);
}

fn objects(
    ui: &mut Ui,
    config: &AppConfig,
    settings: VariantSettings,
    (taking, comparison): (&mut Taking, &Arc<Comparison>),
    wishes: &mut Vec<VariantWish>,
) {
    let objects = &comparison.objects;
    let shown = shown_of(objects.len(), settings.objects(), taking.is_list_unfolded());
    for object in &objects[..shown] {
        ui.push_id(&object.key, |ui| {
            one_object(ui, config, settings, (taking, object), wishes);
        });
    }
    if more(ui, config, objects.len() - shown, 0.0) {
        taking.unfold_list();
    }
    ui.add_space(GAP);
}

/// Сколько строк показать сразу. Одну последнюю за «+ 1 more» не прячут: она заняла бы то же место.
const fn shown_of(count: usize, shown: usize, is_unfolded: bool) -> usize {
    if is_unfolded || count <= shown + 1 {
        count
    } else {
        shown
    }
}

fn one_object(
    ui: &mut Ui,
    config: &AppConfig,
    settings: VariantSettings,
    (taking, object): (&mut Taking, &ChangedObject),
    wishes: &mut Vec<VariantWish>,
) {
    let layout = &config.layout.variants;
    let told = words_of(object);
    let clicks = line(
        ui,
        config,
        Line {
            indent: 0.0,
            height: layout.object_row,
            tick: taking.tick_of(object),
            title: &object.title,
            words: &told,
            is_strong: true,
            spot: object.spot,
        },
    );
    if clicks.is_ticked {
        taking.toggle_object(object);
    }
    wishes.extend(clicks.goes_to.map(VariantWish::GoTo));
    if object.rows.len() < 2 {
        return;
    }
    let is_unfolded = taking.is_unfolded(object);
    let shown = shown_of(object.rows.len(), settings.changes(), is_unfolded);
    for (number, row) in object.rows[..shown].iter().enumerate() {
        ui.push_id(number, |ui| one_row(ui, config, (taking, row), wishes));
    }
    if more(ui, config, object.rows.len() - shown, layout.indent) {
        taking.unfold(object);
    }
}

/// Что сказать рядом с именем объекта. Единственная перемена сказана сразу, и второй строки ей не нужно.
fn words_of(object: &ChangedObject) -> String {
    match object.rows.as_slice() {
        [only] => match &only.title {
            Some(title) => format!("{title} {}", only.words),
            None => only.words.clone(),
        },
        rows => {
            let count = || changes(rows.len());
            object.summary.clone().unwrap_or_else(count)
        }
    }
}

fn one_row(
    ui: &mut Ui,
    config: &AppConfig,
    (taking, row): (&mut Taking, &ChangeRow),
    wishes: &mut Vec<VariantWish>,
) {
    let layout = &config.layout.variants;
    let tick = if taking.is_ticked(row) {
        Tick::On
    } else {
        Tick::Off
    };
    let clicks = line(
        ui,
        config,
        Line {
            indent: layout.indent,
            height: layout.change_row,
            tick,
            title: row.title.as_deref().unwrap_or_default(),
            words: &row.words,
            is_strong: false,
            spot: row.spot,
        },
    );
    if clicks.is_ticked {
        taking.toggle_row(row);
    }
    wishes.extend(clicks.goes_to.map(VariantWish::GoTo));
}

struct Line<'a> {
    indent: f32,
    height: f32,
    tick: Tick,
    title: &'a str,
    words: &'a str,
    is_strong: bool,
    spot: Option<Spot>,
}

/// Что нажали в строке.
#[derive(Default)]
struct Clicks {
    is_ticked: bool,
    goes_to: Option<Spot>,
}

fn line(ui: &mut Ui, config: &AppConfig, line: Line<'_>) -> Clicks {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), line.height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    // Раскрытых строк бывают тысячи. Соседние с видимыми рисуются тоже: до них дотягивается Tab.
    if !ui.is_rect_visible(rect.expand2(Vec2::new(0.0, 2.0 * line.height))) {
        return Clicks::default();
    }
    let place = rect.with_min_x(rect.left() + line.indent);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(place)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let side = config.layout.variants.tick;
    let name = if line.title.is_empty() {
        line.words.to_owned()
    } else if line.is_strong {
        line.title.to_owned()
    } else {
        format!("{} {}", line.title, line.words)
    };
    let mark = tick(&mut row, side, line.tick, &format!("Take {name}"), config);
    if mark.gained_focus() {
        mark.scroll_to_me(None);
    }
    let text = Rect::from_min_max(
        egui::Pos2::new(mark.rect.right() + GAP, rect.top()),
        rect.right_bottom(),
    );
    let sense = if line.spot.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = row.interact(text, row.id().with("words"), sense);
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    let ink = if line.spot.is_some() && response.hovered() {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    let mut job = LayoutJob::default();
    let format = if line.is_strong {
        fonts::strong_format(TEXT, theme.text_primary)
    } else {
        TextFormat::simple(FontId::proportional(TEXT), theme.text_primary)
    };
    job.append(line.title, 0.0, format);
    let gap = if line.title.is_empty() { 0.0 } else { 10.0 };
    let words = TextFormat::simple(FontId::proportional(TEXT), ink);
    job.append(line.words, gap, words);
    job.wrap = TextWrapping::truncate_at_width(text.width());
    let galley = row.painter().layout_job(job);
    let is_cut = galley.elided;
    let corner = egui::Pos2::new(text.left(), text.center().y - galley.size().y / 2.0);
    row.painter().galley(corner, galley, ink);
    draw_focus_ring(&row, text, SMALL_RADIUS, state, config);
    let whole = format!("{} {}", line.title, line.words);
    let whole = whole.trim();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, whole));
    let response = if is_cut {
        response.on_hover_text(whole)
    } else {
        response
    };
    let response = if line.spot.is_some() {
        response.leads_to(&["player.seek"])
    } else {
        response
    };
    let goes_to = line.spot.filter(|_| response.clicked());
    if line.spot.is_some() {
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    Clicks {
        is_ticked: mark.clicked(),
        goes_to,
    }
}

/// «+ 13 more». Отвечает, раскрыли ли остальное.
fn more(ui: &mut Ui, config: &AppConfig, hidden: usize, indent: f32) -> bool {
    if hidden == 0 {
        return false;
    }
    let layout = &config.layout.variants;
    let mut is_opened = false;
    ui.horizontal(|line| {
        line.set_min_height(layout.change_row);
        line.add_space(indent + layout.tick + GAP);
        let words = RichText::new(format!("+ {hidden} more"))
            .size(TEXT)
            .color(config.theme.text_secondary);
        is_opened = line.link(words).clicked();
    });
    is_opened
}

/// Куда прокрутить список после щелчка внизу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollTo {
    Nowhere,
    Undecided,
}

fn footer(
    ui: &mut Ui,
    config: &AppConfig,
    taking: &Taking,
    wishes: &mut Vec<VariantWish>,
) -> ScrollTo {
    let theme = &config.theme;
    let mut scroll = ScrollTo::Nowhere;
    ui.add_space(GAP);
    let rehearsed = taking.rehearsed_now().map(|own| &own.outcome);
    match rehearsed {
        Some(Ok(company)) => told_company(ui, config, company),
        Some(Err(why)) => warning(ui, config, why),
        None => {}
    }
    if let Some(problem) = &taking.problem {
        warning(ui, config, problem);
    }
    ui.add_space(GAP);
    let size = Vec2::new(ui.available_width(), crate::theme::shape::BUTTON_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |line| {
        let undecided = taking.undecided();
        if undecided > 0 {
            let label = format!("{undecided} left to decide");
            let look = ButtonLook::Raised;
            let ready = Availability::enabled();
            if labelled_button(line, None, &label, look, ready, config).clicked() {
                scroll = ScrollTo::Undecided;
            }
        } else {
            let ready = readiness(taking);
            let label = if taking.chosen() == 0 {
                "Take changes".to_owned()
            } else {
                format!("Take {}", changes(taking.chosen()))
            };
            // Ветку могли поправить, пока кнопку держали нажатой. Отпустили её уже над другим выбором — это не согласие на него.
            line.push_id(taking.turn(), |line| {
                let look = ButtonLook::Accent;
                let take = labelled_button(line, None, &label, look, ready, config);
                if take.leads_to(&["variant.accept"]).clicked() {
                    wishes.push(VariantWish::Take);
                }
            });
        }
        line.with_layout(Layout::left_to_right(Align::Center), |rest| {
            let words = RichText::new("One undo step")
                .size(TEXT)
                .color(theme.text_secondary);
            rest.add(Label::new(words).wrap().selectable(false));
        });
    });
    scroll
}

/// Можно ли принимать. Пока примерка считается, кнопка уже на месте: мигать ею незачем, а хозяин веток без примерки не примет.
fn readiness(taking: &Taking) -> Availability {
    let Some(comparison) = taking.comparison() else {
        return Availability::disabled("Still comparing.");
    };
    if comparison.count() == 0 {
        return Availability::disabled("There is nothing to take.");
    }
    if taking.chosen() == 0 && taking.has_staying() {
        return Availability::disabled("Nothing here lives without what you left out.");
    }
    if taking.chosen() == 0 {
        return Availability::disabled("Tick what to take first.");
    }
    match taking.rehearsed_now().map(|own| &own.outcome) {
        Some(Err(_)) => Availability::disabled("These changes cannot be taken like this."),
        _ => Availability::enabled(),
    }
}

fn warning(ui: &mut Ui, config: &AppConfig, words: &str) {
    let words = RichText::new(words).size(TEXT).color(config.theme.conflict);
    ui.add(Label::new(words).wrap());
    ui.add_space(4.0);
}

/// Сколько чужих перемен назвать по имени: дальше перечень длиннее самого списка.
const NAMED: usize = 3;

/// О том, чего человек сам не просил: что едет следом и что остаётся.
fn told_company(ui: &mut Ui, config: &AppConfig, company: &Company) {
    let along = listed(&company.comes_along).map(|list| format!("Also comes along: {list}."));
    let stays = listed(&company.stays).map(|list| {
        let verb = if company.stays.len() == 1 {
            "stays"
        } else {
            "stay"
        };
        format!("{list} {verb} too.")
    });
    for words in along.into_iter().chain(stays) {
        let words = RichText::new(words)
            .size(TEXT)
            .color(config.theme.text_primary);
        ui.add(Label::new(words).wrap());
        ui.add_space(4.0);
    }
}

/// «Track T2», «Wind and Rain», «Wind, Rain, Snow and 2 more».
fn listed(names: &[String]) -> Option<String> {
    let (last, first) = names.split_last()?;
    if first.is_empty() {
        return Some(last.clone());
    }
    if names.len() > NAMED {
        let rest = names.len() - NAMED;
        return Some(format!("{} and {rest} more", names[..NAMED].join(", ")));
    }
    Some(format!("{} and {last}", first.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_names_reads_as_a_sentence() {
        let names = |count: usize| {
            let names = (1..=count).map(|number| format!("Clip {number}"));
            listed(&names.collect::<Vec<_>>())
        };
        assert_eq!(names(0), None);
        assert_eq!(names(1).as_deref(), Some("Clip 1"));
        assert_eq!(names(2).as_deref(), Some("Clip 1 and Clip 2"));
        assert_eq!(names(3).as_deref(), Some("Clip 1, Clip 2 and Clip 3"));
        let long = "Clip 1, Clip 2, Clip 3 and 2 more";
        assert_eq!(names(5).as_deref(), Some(long));
    }
}
