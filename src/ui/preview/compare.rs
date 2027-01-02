//! Шторка сравнения: слева образец или кадр до правки, справа — этот кадр.
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    state::compare::{Against, CompareView, CompareWish, CompareWork},
    theme::{UNTINTED, shape::SMALL_RADIUS},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        menu::{menu_header, menu_marked_row, menu_row, menu_separator},
    },
};
use egui::{
    Align, Align2, CursorIcon, FontId, Layout, Popup, Pos2, Rect, Response, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};

/// За какую полосу вокруг линии её берёт мышь.
const GRIP_WIDTH: f32 = 14.0;
const LINE_WIDTH: f32 = 2.0;
const HANDLE: Vec2 = Vec2::new(6.0, 34.0);
const LABEL_INSET: f32 = 10.0;
const LABEL_HEIGHT: f32 = 24.0;
const LABEL_PADDING: f32 = 9.0;
const LABEL_SIZE: f32 = 12.0;
const MENU_WIDTH: f32 = 300.0;
const ARROW: Vec2 = Vec2::new(8.0, 5.0);
/// Длиннее этого имя образца обрезается.
const LONGEST_NAME: usize = 28;
const BUTTON_RISE: f32 = 14.0;
const BUTTON_PLACE: Vec2 = Vec2::new(180.0, 30.0);
/// Шторка не уходит за край: оттуда её было бы не достать.
const REACH: std::ops::RangeInclusive<f32> = 0.02..=0.98;

/// Кадр в просмотре и видимая часть просмотра.
#[derive(Clone, Copy)]
pub(super) struct CompareStage {
    pub(super) frame: Rect,
    pub(super) visible: Rect,
}

impl CompareStage {
    fn line(&self, view: &CompareView) -> f32 {
        self.frame.left() + self.frame.width() * view.divider
    }
}

/// Закрывает левую часть кадра тем, с чем его сравнивают.
pub(super) fn paint(ui: &Ui, stage: CompareStage, view: &CompareView) {
    let Some(left) = view.shown.left.filter(|_| view.is_open) else {
        return;
    };
    let line = stage.line(view);
    let seen = stage.visible.with_max_x(line.min(stage.visible.right()));
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let painter = ui.painter().with_clip_rect(seen);
    painter.image(left, stage.frame, whole, UNTINTED);
}

/// Линия, подписи и кнопка подгонки. Рисуются поверх остального и первыми получают мышь.
pub(super) fn controls(
    ui: &mut Ui,
    stage: CompareStage,
    view: &mut CompareView,
    config: &AppConfig,
) {
    if !view.is_open || view.shown.left.is_none() {
        return;
    }
    follow_line(ui, stage, view, config);
    let line = stage.line(view);
    let seen = stage.frame.intersect(stage.visible);
    let top = seen.top() + LABEL_INSET;
    let at = Pos2::new(seen.left() + LABEL_INSET, top);
    let left = label(ui, at, &left_name(view), LabelRole::Menu, config)
        .on_hover_text("Choose what to compare with");
    let left = left.on_hover_cursor(CursorIcon::PointingHand);
    choose_other(&left, view, config);
    let at = Pos2::new(line.max(left.rect.right()) + LABEL_INSET, top);
    if at.x + LABEL_INSET < seen.right() {
        label(ui, at, "This shot", LabelRole::Caption, config);
    }
    sample_button(ui, seen, view, config);
}

fn left_name(view: &CompareView) -> String {
    match (view.against, &view.shown.sample) {
        (Against::Sample, Some(name)) => format!("{} (sample)", shortened(name)),
        (Against::Sample, None) | (Against::Before, _) => "Before".to_owned(),
    }
}

fn shortened(name: &str) -> String {
    if name.chars().count() <= LONGEST_NAME {
        return name.to_owned();
    }
    let start: String = name.chars().take(LONGEST_NAME - 1).collect();
    format!("{start}…")
}

fn follow_line(ui: &mut Ui, stage: CompareStage, view: &mut CompareView, config: &AppConfig) {
    let line = stage.line(view);
    let seen = stage.frame.intersect(stage.visible);
    let grip = Rect::from_center_size(
        Pos2::new(line, seen.center().y),
        Vec2::new(GRIP_WIDTH, seen.height()),
    );
    let id = ui.id().with("compare-divider");
    let response = ui
        .interact(grip, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    response
        .widget_info(|| egui::WidgetInfo::slider(true, f64::from(view.divider), "Compare divider"));
    if response.was_double_clicked() {
        view.divider = CompareView::MIDDLE;
    } else if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let place = (pointer.x - stage.frame.left()) / stage.frame.width();
        view.divider = place.clamp(*REACH.start(), *REACH.end());
    }
    let line = stage.line(view);
    let painter = ui.painter().with_clip_rect(stage.visible);
    let ink = config.theme.overlay_text;
    painter.vline(line, seen.y_range(), Stroke::new(LINE_WIDTH, ink));
    let handle = Rect::from_center_size(Pos2::new(line, seen.center().y), HANDLE);
    painter.rect_filled(handle, HANDLE.x / 2.0, ink);
}

fn choose_other(label: &Response, view: &mut CompareView, config: &AppConfig) {
    Popup::menu(label).show(|menu| {
        // Самая длинная строка — имя образца с галочкой справа.
        menu.set_min_width(MENU_WIDTH);
        menu_header(menu, "Compare with", config);
        let is_before = view.against == Against::Before;
        if menu_marked_row(menu, "This shot before corrections", is_before, config).clicked() {
            view.against = Against::Before;
        }
        if let Some(name) = &view.shown.sample {
            let name = format!("Sample: {}", shortened(name));
            if menu_marked_row(menu, &name, !is_before, config).clicked() {
                view.against = Against::Sample;
            }
        }
        menu_separator(menu, config);
        if menu_row(menu, "Use this frame as the sample", config).clicked() {
            view.wish = Some(CompareWish::TakeSample);
        }
    });
}

/// Главная кнопка внизу кадра: сначала взять образец, потом подогнать под него.
fn sample_button(ui: &mut Ui, seen: Rect, view: &mut CompareView, config: &AppConfig) {
    let (text, names, hint, wish): (_, &[&str], _, _) = if view.is_against_sample() {
        (
            "Match color",
            &["color.match"],
            "Add a correction that makes this shot look like the sample",
            CompareWish::Match,
        )
    } else if view.shown.sample.is_none() {
        (
            "Use as sample",
            &[],
            "Remember this frame, then go to another shot and match its color",
            CompareWish::TakeSample,
        )
    } else {
        return;
    };
    let availability = match view.shown.work {
        CompareWork::Idle => Availability::enabled(),
        CompareWork::Taking | CompareWork::Matching => {
            Availability::disabled("Looking at the picture")
        }
    };
    let center = Pos2::new(
        seen.center().x,
        seen.bottom() - BUTTON_RISE - BUTTON_PLACE.y / 2.0,
    );
    let place = Rect::from_center_size(center, BUTTON_PLACE);
    if !seen.contains_rect(place) {
        return;
    }
    // Кнопка лежит поверх кадра и места в панели не занимает: иначе съехала бы строка под кадром.
    let builder = UiBuilder::new().id_salt("compare-button").max_rect(place);
    let mut above = ui.new_child(builder.layout(Layout::top_down(Align::Center)));
    let clicked = labelled_button(
        &mut above,
        None,
        text,
        ButtonLook::Contrast,
        availability,
        config,
    )
    .on_hover_text(hint)
    .leads_to(names)
    .about([deed::UNDER_PLAYHEAD])
    .clicked();
    if clicked {
        view.wish = Some(wish);
    }
}

/// Что будет, если щёлкнуть по подписи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LabelRole {
    Caption,
    /// Открывает список, и стрелка это показывает.
    Menu,
}

/// Подпись половины кадра на тёмной плашке.
fn label(ui: &mut Ui, at: Pos2, text: &str, role: LabelRole, config: &AppConfig) -> Response {
    let theme = &config.theme;
    let font = FontId::proportional(LABEL_SIZE);
    let text_size = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), theme.overlay_text)
        .size();
    let (arrow, sense) = match role {
        LabelRole::Caption => (0.0, Sense::hover()),
        LabelRole::Menu => (ARROW.x + LABEL_PADDING, Sense::click()),
    };
    let size = Vec2::new(text_size.x + 2.0 * LABEL_PADDING + arrow, LABEL_HEIGHT);
    let rect = Rect::from_min_size(at, size);
    let response = ui.interact(rect, ui.id().with(("compare-label", role)), sense);
    let painter = ui.painter();
    painter.rect_filled(rect, SMALL_RADIUS, theme.overlay_bg);
    let start = rect.left_center() + Vec2::new(LABEL_PADDING, 0.0);
    painter.text(start, Align2::LEFT_CENTER, text, font, theme.overlay_text);
    if role == LabelRole::Menu {
        let tip = rect.right_center() + Vec2::new(-LABEL_PADDING - ARROW.x / 2.0, ARROW.y / 2.0);
        let corner = |side: f32| tip + Vec2::new(side * ARROW.x / 2.0, -ARROW.y);
        painter.add(egui::Shape::convex_polygon(
            vec![tip, corner(1.0), corner(-1.0)],
            theme.overlay_text,
            Stroke::NONE,
        ));
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
    response
}
