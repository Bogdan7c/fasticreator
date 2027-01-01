//! Клип таймлайна: рисованная плашка с киноплёнкой, волной и названием.
//! Видео показывает кадры, аудио волну, текст и эффекты простую плашку.
//!
//! Плашка рисуется по готовому прямоугольнику: место ей выделяет таймлайн из общего перевода
//! время↔пиксели. Раньше виджет сам занимал место в раскладке egui и растягивал короткий клип
//! до декоративной минимальной ширины — из-за этого клипы расходились с линейкой.

// Импортируем живописец: плашка рисуется в области дорожки, а не в своём элементе раскладки.
use egui::Painter;
// Импортируем прямоугольник: размер плашки приходит снаружи.
use egui::Rect;
// Импортируем точку для фигур кадров.
use egui::Pos2;
// Импортируем цвет заливок.
use egui::Color32;
// Импортируем шрифт названия.
use crate::theme::fonts;
use crate::theme::shape::CARD_RADIUS;
use egui::text::{LayoutJob, TextWrapping};
use egui::{FontId, Rangef, Stroke, Vec2};
// Импортируем конфиг для бирюзовой рамки.
use crate::config::{AppConfig, AppTheme};
// Импортируем тип клипа, тип дорожки и состояние признаков контрола.
use crate::model::motion::{Edge, MotionKind, MotionPlace};
use crate::model::project::{Clip, ClipMotion};
use crate::model::time::Time;
// Импортируем короткую строку времени для подписи.
use crate::state::format_timecode_short;
use crate::widgets::chrome::draw_focus_ring_in;
use crate::widgets::control::{Availability, ControlState, Selection, selection_stroke};
use crate::widgets::{particle_art, shape_art};

/// Высота строки с названием и длительностью.
const CLIP_TITLE_HEIGHT: f32 = 18.0;
/// Силуэт фигуры перед именем клипа.
const SHAPE_MARK: Vec2 = Vec2::new(13.0, 9.0);
const TITLE_INSET: f32 = 8.0;
/// Уже этого длительность не помещается рядом с именем.
const DURATION_MIN_WIDTH: f32 = 96.0;
/// Точка перед числом правок.
const EFFECT_DOT_RADIUS: f32 = 2.5;
const EFFECT_DOT_GAP: f32 = 4.0;
/// Отступ начинки от нижней кромки клипа.
const CLIP_BODY_MARGIN: f32 = 2.0;

/// Как изменён ход времени клипа; у обычного клипа пусто.
fn retime_note(clip: &Clip) -> String {
    let rounded = |speed: f64| (speed * 100.0).round() / 100.0;
    let speed = if clip.speed().is_normal() {
        String::new()
    } else if clip.speed().constant().is_some() {
        format!("{}x ", rounded(clip.average_speed()))
    } else {
        let (slowest, fastest) = clip.speed().extremes();
        let (slowest, fastest) = (rounded(slowest), rounded(fastest));
        // Точка только что поставлена, а скорости по обе стороны ещё одинаковы.
        if slowest < fastest {
            format!("{slowest}–{fastest}x ")
        } else if slowest == 1.0 {
            String::new()
        } else {
            format!("{slowest}x ")
        }
    };
    match clip.motion() {
        ClipMotion::Forward => speed,
        ClipMotion::Reverse => format!("Reverse {speed}"),
        ClipMotion::Hold => "Still ".to_owned(),
    }
}

/// Показывает, где клип ещё появляется или уже уходит: нарастание — затенённым углом, прочие движения
/// — штриховкой с именем.
fn paint_edges(painter: &Painter, body: Rect, clip: &Clip, theme: &AppTheme) {
    let points_per_tick = body.width() / clip.duration().ticks().max(1) as f32;
    let width_of = |length: Time| length.ticks() as f32 * points_per_tick;
    let Some(subject) = clip.motion_subject() else {
        let fades = clip.fades();
        paint_ramp(painter, body, Edge::In, width_of(fades.fade_in()), theme);
        paint_ramp(painter, body, Edge::Out, width_of(fades.fade_out()), theme);
        return;
    };
    for edge in Edge::BOTH {
        let Some(motion) = clip.motions().longest_at(edge) else {
            continue;
        };
        let width = width_of(clip.edge_motion(edge));
        let is_fade = matches!(
            motion.kind(),
            MotionKind::Move { movement, .. } if movement.only_fades()
        );
        if is_fade {
            paint_ramp(painter, body, edge, width, theme);
        } else {
            paint_zone(
                painter,
                body,
                edge,
                width,
                motion.kind().label(subject),
                theme,
            );
        }
    }
}

/// Затенённый угол: видимость или громкость здесь растёт от нуля.
fn paint_ramp(painter: &Painter, body: Rect, edge: Edge, width: f32, theme: &AppTheme) {
    if width <= 0.0 {
        return;
    }
    let (corner, inward) = match edge {
        Edge::In => (body.left_top(), 1.0),
        Edge::Out => (body.right_top(), -1.0),
    };
    let bottom = Pos2::new(corner.x, body.bottom());
    let full = Pos2::new(corner.x + width * inward, corner.y);
    painter.add(egui::Shape::convex_polygon(
        vec![corner, full, bottom],
        theme.fade_shade,
        Stroke::NONE,
    ));
    painter.line_segment([bottom, full], Stroke::new(1.0, theme.fade_line));
}

/// Расстояние между линиями штриховки.
const HATCH_STEP: f32 = 7.0;
/// Уже этого имя движения уже не помещается.
const NAMED_ZONE: f32 = 34.0;

/// Штриховка: место, длина которого не зависит от длины клипа.
pub fn paint_hatch(painter: &Painter, zone: Rect, theme: &AppTheme) {
    let shown = zone.intersect(painter.clip_rect());
    if !shown.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(shown);
    painter.rect_filled(zone, 0.0, theme.fade_shade);
    let stroke = Stroke::new(1.0, theme.fade_line.gamma_multiply(0.5));
    // Линии считаются от края клипа: при прокрутке таймлайна штриховка едет вместе с ним.
    let skipped = ((shown.left() - zone.left()) / HATCH_STEP).floor().max(0.0);
    let mut x = zone.left() + skipped * HATCH_STEP - zone.height();
    while x < shown.right() {
        let foot = Pos2::new(x, zone.bottom());
        let head = Pos2::new(x + zone.height(), zone.top());
        painter.line_segment([foot, head], stroke);
        x += HATCH_STEP;
    }
}

/// Заштрихованный край: здесь идёт движение, и от подрезки клипа его длина не меняется.
fn paint_zone(painter: &Painter, body: Rect, edge: Edge, width: f32, name: &str, theme: &AppTheme) {
    let zone = match edge {
        Edge::In => body.with_max_x(body.left() + width),
        Edge::Out => body.with_min_x(body.right() - width),
    };
    paint_hatch(painter, zone, theme);
    let painter = painter.with_clip_rect(zone.intersect(painter.clip_rect()));
    let border = match edge {
        Edge::In => zone.right(),
        Edge::Out => zone.left(),
    };
    painter.vline(border, zone.y_range(), Stroke::new(1.0, theme.fade_line));
    if zone.width() >= NAMED_ZONE {
        painter.text(
            zone.center(),
            egui::Align2::CENTER_CENTER,
            name,
            FontId::proportional(9.5),
            theme.clip_label,
        );
    }
}

/// Имена движений, которые идут всё время. Показываются, пока хватает места.
fn paint_running_motions(painter: &Painter, params: ClipChipParams<'_>, place: Rect) {
    let clip = params.clip;
    let Some(subject) = clip.motion_subject() else {
        return;
    };
    let theme = &params.config.theme;
    let mut left = place.left() + TITLE_INSET;
    let running = clip.motions().active();
    for motion in running.filter(|one| one.place() == MotionPlace::During) {
        let name = motion.kind().label(subject).to_owned();
        let name = painter.layout_no_wrap(name, FontId::proportional(9.0), theme.clip_label);
        let size = name.size() + Vec2::new(8.0, 2.0);
        if left + size.x > place.right() {
            return;
        }
        let corner = Pos2::new(left, place.center().y - size.y / 2.0);
        let tag = Rect::from_min_size(corner, size);
        painter.rect_filled(tag, 3.0, theme.fade_shade);
        painter.galley(corner + Vec2::new(4.0, 1.0), name, theme.clip_label);
        left = tag.right() + 4.0;
    }
}

/// Чем клип служит в кадре.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShownAs {
    Itself,
    /// Только своей формой: им вырезан другой клип.
    Mask,
    /// Картинкой каждой частицы.
    Particle,
    /// Самим собой, и вдобавок на него садятся частицы.
    Obstacle,
}

impl ShownAs {
    /// Виден ли клип в кадре сам.
    const fn is_seen(self) -> bool {
        matches!(self, Self::Itself | Self::Obstacle)
    }
}

// Пакет параметров плашки клипа вместо восьми отдельных аргументов.
#[derive(Debug, Clone, Copy)]
// Объявляем публичную структуру параметров.
pub struct ClipChipParams<'a> {
    // Данные клипа для имени и длительности.
    pub clip: &'a Clip,
    // Заливка плашки из темы.
    pub fill: Color32,
    // Конфиг с бирюзовым цветом рамки.
    pub config: &'a AppConfig,
    /// Участвует ли дорожка в результате: скрытая и заглушённая бледнеют, как выключенный клип.
    pub track: TrackPresence,
    /// Сколько клипов внутри группы. `None` — клип не группа.
    pub inside: Option<usize>,
    /// Клип нужен только своей формой: на экране его самого нет.
    pub shown_as: ShownAs,
    // Место знака поверх плашки: имя и длительность под него не заходят.
    pub sign: Option<Rect>,
}

/// Видно ли и слышно ли то, что лежит на дорожке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackPresence {
    Active,
    Silenced,
}

/// Место начинки: всё под строкой названия, без захода на скруглённую рамку.
pub fn clip_body(chip: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(chip.left(), chip.top() + CLIP_TITLE_HEIGHT),
        Pos2::new(chip.right(), chip.bottom() - CLIP_BODY_MARGIN),
    )
}

// Рисуем клип таймлайна в готовом прямоугольнике.
pub fn clip_chip(
    // Живописец дорожки: он уже ограничен видимой частью области времени.
    painter: &Painter,
    // Прямоугольник клипа: место считает таймлайн из времени клипа и масштаба.
    rect: Rect,
    // Пакет параметров плашки одной структурой.
    params: ClipChipParams<'_>,
    // Состояние признаков плашки: выделение по модели, мышь и фокус от egui.
    state: ControlState,
    // Рисует содержимое материала: виджет не знает, откуда берутся кадры и волна.
    paint_body: impl FnOnce(&Painter, Rect),
) {
    // Заливаем плашку цветом типа дорожки.
    painter.rect_filled(rect, CARD_RADIUS, params.fill);
    let body = clip_body(rect);
    paint_body(painter, body);
    paint_edges(painter, body, params.clip, &params.config.theme);
    // Маску на экране не видно, но она работает: её имя остаётся ярким.
    if !params.shown_as.is_seen() {
        painter.rect_filled(rect, CARD_RADIUS, params.config.theme.clip_veil);
    }
    paint_title(painter, rect, params);
    if !params.clip.enabled() || params.track == TrackPresence::Silenced {
        painter.rect_filled(rect, CARD_RADIUS, params.config.theme.clip_veil);
    }
    painter.rect_stroke(
        // Обводим прямоугольник клипа по краю.
        rect,
        // Скругление рамки 6 пикселей.
        CARD_RADIUS,
        // Рамка 2 пикселя цветом выбора.
        selection_stroke(&params.config.theme, state, 2.0),
        // Линия строго по краю.
        egui::StrokeKind::Inside,
    );
    // Кольцо клавиатурного фокуса обводит плашку целиком.
    draw_focus_ring_in(painter.clone(), rect, CARD_RADIUS, state, params.config);
}

/// Где кончается строка с именем: у края видимой части, а на низком клипе — у знака, который стоит в той же строке.
fn title_end(chip: Rect, shown: Rect, sign: Option<Rect>) -> f32 {
    let line = Rangef::new(chip.top(), chip.top() + CLIP_TITLE_HEIGHT);
    let edge = shown.right() - TITLE_INSET;
    let sign = sign.filter(|sign| sign.y_range().intersects(line));
    sign.map_or(edge, |sign| edge.min(sign.left() - TITLE_INSET))
}

/// Имя и длительность в видимой части клипа: у длинного клипа, начало которого уехало
/// за край, имя остаётся на экране.
fn paint_title(painter: &Painter, rect: Rect, params: ClipChipParams<'_>) {
    let theme = &params.config.theme;
    let shown = rect.intersect(painter.clip_rect());
    if !shown.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(shown);
    let middle = rect.top() + CLIP_TITLE_HEIGHT / 2.0;
    let mut right = title_end(rect, shown, params.sign);
    // Сколько места у строки вместе с отступами.
    let room = right + TITLE_INSET - shown.left();
    if room >= DURATION_MIN_WIDTH {
        let length = format_timecode_short(params.clip.duration());
        let lay_out = |text| painter.layout_no_wrap(text, fonts::digits(9.5), theme.clip_meta);
        let mut text = lay_out(retime_note(params.clip) + &length);
        // На узком клипе пояснение о скорости уступает место: длительность нужнее.
        if text.size().x > room - 2.0 * TITLE_INSET {
            text = lay_out(length);
        }
        let corner = Pos2::new(right - text.size().x, middle - text.size().y / 2.0);
        let place = Rect::from_min_size(corner, text.size());
        painter.galley(corner, text, theme.clip_meta);
        right = place.left() - TITLE_INSET;
        right = paint_effect_count(&painter, params, right, middle) - TITLE_INSET;
    }
    let mut left = shown.left() + TITLE_INSET;
    // Фигуру узнают по силуэту: имена у них похожие, а клипов в сцене много.
    if let Some(shape) = params.clip.shape() {
        let corner = Pos2::new(left, middle - SHAPE_MARK.y / 2.0);
        let place = Rect::from_min_size(corner, SHAPE_MARK);
        shape_art::paint(&painter, place, shape.kind(), theme.clip_meta);
        left = place.right() + TITLE_INSET;
    }
    if params.clip.simulation().is_some() {
        let corner = Pos2::new(left, middle - SHAPE_MARK.y / 2.0);
        let place = Rect::from_min_size(corner, SHAPE_MARK);
        particle_art::mark(&painter, place, theme.clip_meta);
        left = place.right() + TITLE_INSET;
    }
    let mut title = params.clip.title().to_owned();
    if let Some(inside) = params.inside {
        let arrow = group_arrow(shown);
        paint_arrow(&painter, arrow, params.clip.is_folded(), theme.clip_label);
        left = arrow.right() + TITLE_INSET / 2.0;
        title = format!("{title} · {inside} inside");
    }
    match params.shown_as {
        ShownAs::Itself => {}
        ShownAs::Mask => title = format!("{title} · mask"),
        ShownAs::Particle => title = format!("{title} · particle"),
        ShownAs::Obstacle => title = format!("{title} · catches particles"),
    }
    let mut name =
        LayoutJob::simple_singleline(title, FontId::proportional(11.0), theme.clip_label);
    name.wrap = TextWrapping::truncate_at_width((right - left).max(0.0));
    let name = painter.layout_job(name);
    painter.galley(
        Pos2::new(left, middle - name.size().y / 2.0),
        name.clone(),
        theme.clip_label,
    );
    let free = Rect::from_x_y_ranges(
        left + name.size().x..=right.max(left + name.size().x),
        rect.top()..=rect.top() + CLIP_TITLE_HEIGHT,
    );
    paint_running_motions(&painter, params, free);
}

/// Сколько на клипе правок. Точка полая, когда все они выключены. Возвращает левый край отметки.
/// Место стрелки, которая сворачивает группу, на видимой части её плашки.
pub fn group_arrow(shown: Rect) -> Rect {
    const SIDE: f32 = 16.0;
    let middle = shown.top() + CLIP_TITLE_HEIGHT / 2.0;
    let center = Pos2::new(shown.left() + TITLE_INSET / 2.0 + SIDE / 2.0, middle);
    Rect::from_center_size(center, egui::Vec2::splat(SIDE)).intersect(shown)
}

/// Стрелка смотрит вниз, пока группа раскрыта, и вправо, пока свёрнута.
fn paint_arrow(painter: &Painter, place: Rect, is_folded: bool, ink: Color32) {
    let (center, reach) = (place.center(), 3.5);
    let points = if is_folded {
        [(-0.6, -1.0), (0.8, 0.0), (-0.6, 1.0)]
    } else {
        [(-1.0, -0.6), (1.0, -0.6), (0.0, 0.8)]
    };
    let points = points.map(|(x, y)| center + egui::vec2(x, y) * reach);
    painter.add(egui::Shape::convex_polygon(
        points.to_vec(),
        ink,
        Stroke::NONE,
    ));
}

fn paint_effect_count(
    painter: &Painter,
    params: ClipChipParams<'_>,
    right: f32,
    middle: f32,
) -> f32 {
    let Some(count) = EffectCount::of(params.clip) else {
        // Отметки нет, и отступ до имени остаётся прежним.
        return right + TITLE_INSET;
    };
    let ink = params.config.theme.clip_meta;
    let number = painter.layout_no_wrap(count.shown().to_string(), fonts::digits(9.5), ink);
    let corner = Pos2::new(right - number.size().x, middle - number.size().y / 2.0);
    painter.galley(corner, number, ink);
    let center = Pos2::new(corner.x - EFFECT_DOT_GAP - EFFECT_DOT_RADIUS, middle);
    match count {
        EffectCount::Working(_) => painter.circle_filled(center, EFFECT_DOT_RADIUS, ink),
        EffectCount::AllOff(_) => {
            painter.circle_stroke(center, EFFECT_DOT_RADIUS, Stroke::new(1.0, ink))
        }
    };
    center.x - EFFECT_DOT_RADIUS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectCount {
    Working(usize),
    AllOff(usize),
}

impl EffectCount {
    /// `None` — правок на клипе нет.
    fn of(clip: &Clip) -> Option<Self> {
        let effects = clip.effects();
        let instances = effects.instances();
        let working = instances.iter().filter(|it| effects.is_working(it)).count();
        match (working, instances.len()) {
            (0, 0) => None,
            (0, all) => Some(Self::AllOff(all)),
            (working, _) => Some(Self::Working(working)),
        }
    }

    const fn shown(self) -> usize {
        match self {
            Self::Working(count) | Self::AllOff(count) => count,
        }
    }
}

// Описываем плашку для программы чтения с экрана: имя клипа и его выбранность.
pub fn announce_clip_chip(
    // Отклик плашки: он несёт признак выбранности и право на подсказку.
    response: &egui::Response,
    // Данные клипа для подписи и подсказки.
    clip: &Clip,
    // Отметка выбора клипа.
    selection: Selection,
) {
    // Имя клипа и его выбранность нужны программе чтения с экрана.
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            selection.is_selected(),
            clip.title(),
        )
    });
    // Во время жеста подсказка закрыла бы соседнюю дорожку и числа самой правки.
    if response.ctx.input(|input| input.pointer.any_down()) {
        return;
    }
    // Подсказка показывает границы клипа: секунды здесь нужны только для подписи.
    // Копия отклика нужна потому, что показ подсказки забирает отклик себе.
    response.clone().on_hover_text(format!(
        "{}: {:.1}s - {:.1}s",
        clip.title(),
        clip.start().as_secs_f64(),
        clip.end().as_secs_f64()
    ));
}

// Признаки плашки: мышь и фокус приходят от отклика, выделение — от модели.
pub fn clip_chip_state(
    // Отклик плашки из области дорожки.
    response: &egui::Response,
    // Отметка выбора клипа.
    selection: Selection,
) -> ControlState {
    // Доступность полная: плашку клипа панель не выключает.
    ControlState::of(response, selection, Availability::enabled())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        effects::BuiltInEffect,
        fixtures::{Fixture, FixtureId},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        speed_curve::{SpeedCurve, SpeedPoint, SpeedRamp},
        time::{Time, TimeRange},
    };
    use crate::test_support::DirectEdits;

    /// Пояснение у клипа, где с третьей секунды начинается вторая скорость.
    fn note(first: f32, second: f32) -> String {
        let seconds = |value| Time::try_from_secs_f64(value).unwrap();
        let speed = |value| Speed::from_multiplier(value).unwrap();
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Video, "V1");
        let streams = MediaStreams::only(MediaKind::Video);
        let spec = MediaSourceSpec::new("clip.mp4", streams, seconds(8.0));
        let source = project.add_source(spec).unwrap();
        let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
        let spec = ClipSpec::media("clip", source, range, Time::ZERO, Speed::NORMAL);
        let clip = project.add_clip(track, spec).unwrap();
        let point = SpeedPoint {
            at: seconds(3.0),
            speed: speed(second),
            ramp: SpeedRamp::default(),
        };
        let curve = SpeedCurve::new(speed(first), vec![point]).unwrap();
        project.set_clip_speed(clip, curve).unwrap();
        retime_note(project.clip(clip).unwrap())
    }

    /// Выключенная папка гасит своё содержимое: такие правки в счёт не идут.
    #[test]
    fn a_clip_counts_its_working_effects() {
        let mut project = Fixture::load(FixtureId::Demo).into_project();
        let video = |clip: &&Clip| clip.accepts_masks();
        let clips = project.tracks().iter();
        let clip = clips.flat_map(|track| track.clips()).find(video).unwrap();
        let clip = clip.id();
        let count = |project: &Project| EffectCount::of(project.clip(clip).unwrap());
        let project = &mut project;
        assert_eq!(count(project), None);
        let mut add = |kind: BuiltInEffect| project.add_clip_effect(clip, kind.into()).unwrap();
        let effects = [BuiltInEffect::Correction, BuiltInEffect::Vignette].map(&mut add);
        assert_eq!(count(project), Some(EffectCount::Working(2)));
        for effect in effects {
            project
                .set_clip_effect_enabled(clip, effect, false)
                .unwrap();
        }
        assert_eq!(count(project), Some(EffectCount::AllOff(2)));
    }

    #[test]
    fn the_title_names_a_range_only_when_speeds_differ() {
        assert_eq!(note(0.5, 4.0), "0.5–4x ");
        assert_eq!(note(1.0, 1.0), "");
        assert_eq!(note(2.0, 2.0), "2x ");
    }

    /// На высоком клипе знак стоит ниже строки с длительностью и ей не мешает, а на низком строка одна на двоих, и длительность кончается раньше знака.
    #[test]
    fn the_length_gives_way_to_the_sign_on_a_low_clip() {
        let chip = |height| Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, height));
        let sign = |chip: Rect| {
            let corner = chip.right_bottom() - Vec2::splat(19.0);
            Rect::from_min_size(corner, Vec2::splat(16.0))
        };
        let end = |chip: Rect| title_end(chip, chip, Some(sign(chip)));
        assert_eq!(end(chip(60.0)), title_end(chip(60.0), chip(60.0), None));
        let low = chip(26.0);
        assert!(end(low) < sign(low).left());
        // Начало и конец клипа уехали за край панели: знак стоит в видимой части, и считают от неё.
        let shown = low.with_max_x(120.0);
        assert!(title_end(low, shown, Some(sign(shown))) < sign(shown).left());
    }
}
