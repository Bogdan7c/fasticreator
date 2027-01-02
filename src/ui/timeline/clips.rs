//! Клипы дорожки: отрисовка плашек, выбор, перемещение, обрезка и предпросмотр жеста.
//!
//! Клип размещается абсолютно по времени: место плашки считает общее окно времени
//! ([`TimelineView`]), а не цепочка элементов раскладки. Поэтому короткий клип остаётся коротким,
//! соседи не сдвигаются, а граница плашки совпадает с делением линейки.
//!
//! За что именно взялся пользователь, решает [`crate::ui::timeline::grab`]: края плашки имеют
//! приоритет над телом. Что из этого следует — решает `ui::timeline::gesture`: он держит стартовые
//! значения жеста и собирает команды. Здесь — только ввод и рисование: этот модуль не меняет
//! документ и не решает, что попадёт в историю правок.

use crate::model::knowledge::KnownProject;
use crate::model::project::{NewRow, NewTrackPlace};
use crate::model::time::Time;
use crate::state::drag::TimelineDrag;
use crate::ui::timeline::ClipChoice;
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::{LeadsTo as _, Onward};
use crate::widgets::hand::hand_modifiers;
// Импортируем прямоугольник, границы, живописец и отклик: плашка рисуется по готовому месту.
use egui::{Color32, Painter, PointerButton, Pos2, Rangef, Rect, Response, Sense, Stroke, Ui};
// Импортируем вид курсора: за край плашки тянут обрезку, за тело — перемещение.
use egui::CursorIcon;

// Импортируем конфиг: высоты дорожек, цвета и подписи берутся из него.
use crate::config::{AppConfig, AppTheme};
// Импортируем действия интерфейса: панель возвращает их владельцу документа.
use crate::editor::EditorAction;
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::ClipId;
use crate::model::keyframe::{KeyframeParameter, StyleParameter};
// Импортируем клип, дорожку и вид дорожки.
use crate::model::project::{Clip, Project, Track, TrackKind};
// Импортируем состояние интерфейса: выделение, инструмент и активный жест.
use crate::state::UiState;
// Импортируем состояние жеста: предпросмотр и конфликт размещения.
use crate::state::drag::DragKind;
// Импортируем таймлайн: перевод времени в координаты и раскладку строк.
use crate::timeline::layout::TimelineFrame;
// Импортируем видимое окно времени.
use crate::timeline::view::TimelineView;
// Импортируем разбор нажатия по плашке: он решает, за что взялся пользователь.
use crate::ui::timeline::grab::{ClipGrab, edge_grab_width, grab_at};
// Импортируем видимую часть дорожки: какие клипы попадают в кадр и где стоят их плашки.
use crate::ui::timeline::visible::{
    free_space_after, free_space_before, full_range, visible_clips, visual_range,
};
// Импортируем машину жеста: она решает, что отправить документу.
use crate::ui::timeline::gesture::{self, DragEnd, DragStep, EditModes};
// Импортируем раскладку дорожек: предпросмотр встаёт по строкам дорожек.
use crate::ui::timeline::rows::TrackRows;
// Импортируем доступность контрола и его признаки.
use crate::widgets::clip::{
    ClipChipParams, ShownAs, TrackPresence, announce_clip_chip, clip_chip, clip_chip_state,
};
// Импортируем отметку выбора: она приходит от модели состояния интерфейса.
use crate::widgets::control::Selection;
// Импортируем подписи доступности и инструмент таймлайна.
use crate::state::timeline::TimelineTool;
// Импортируем оболочку намерений панели: контекстное меню берёт готовый план удаления,
// но этому модулю нужно вернуть только документные действия.
use super::keyframes;
use super::volume_line::{self, VolumeLineView};
use super::{
    blade, clip_menu, fade_handles, fall_marks, fine_trim, former_marks, groups, pointing_marks,
    speed_line, variant_marks,
};
use crate::ui::timeline::TimelineAction;
use crate::ui::timeline::clip_body::{ClipBody, ClipVisuals};

// Отступ плашки клипа от кромок дорожки сверху и снизу.
pub(super) const CLIP_VERTICAL_INSET_PX: f32 = 3.0;
// Величина, на которую тень перемещения смещена от плашки.
const DRAG_SHADOW_OFFSET_PX: f32 = 3.0;
// Прозрачность заливки тени перемещения.
const DRAG_SHADOW_ALPHA: f32 = 0.35;
// Толщина направляющей обрезки.
const TRIM_GUIDE_WIDTH: f32 = 2.0;
// Толщина рамки выделения областью.
const MARQUEE_STROKE_WIDTH: f32 = 1.0;
// Прозрачность заливки рамки выделения.
const MARQUEE_FILL_ALPHA: f32 = 0.18;
// Ширина полосы захвата края, нарисованной на плашке.
const EDGE_HANDLE_WIDTH_PX: f32 = 2.0;

// Всё, что нужно отрисовке и вводу клипов: геометрия, документ и раскладка строк.
#[derive(Clone, Copy)]
pub struct ClipsContext<'a> {
    // Области кадра: колонка заголовков, область времени, линейка и дорожки.
    pub frame: TimelineFrame,
    // Видимое окно времени: единственный перевод время→пиксели.
    pub view: TimelineView,
    // Вертикальная раскладка дорожек: по ней предпросмотр встаёт на нужную строку.
    pub rows: TrackRows<'a>,
    /// Кадры и волны клипов.
    pub visuals: &'a dyn ClipVisuals,
    // Конфиг с высотами дорожек, цветами клипов и размерами заголовка.
    pub config: &'a AppConfig,
    // Документ проекта: только чтение.
    pub document: &'a KnownProject<'a>,
    /// Документ без предпросмотра: от него считается перетаскивание.
    pub before_drag: &'a Project,
    // Режимы монтажа кадра: прилипание, магнит и связь клипов.
    pub modes: EditModes,
}

// Рисуем и обслуживаем клипы одной дорожки.
pub fn show_clips(
    // Контекст содержимого прокрутки: строки дорожек уже разложены.
    ui: &mut Ui,
    // Всё, что нужно клипам: геометрия, документ и конфиг.
    ctx: ClipsContext<'_>,
    // Состояние интерфейса: выделение, инструмент и активный жест.
    state: &mut UiState,
    // Дорожка, клипы которой рисуются.
    track: &Track,
    // Строка дорожки в координатах содержимого прокрутки.
    row: Rect,
    // Действия кадра: панель собирает их, а применяет владелец документа.
    actions: &mut Vec<TimelineAction>,
    // Клипы, которых коснулась рамка выделения.
    marquee_hits: &mut Vec<ClipId>,
) {
    // Область клипов дорожки: горизонталь области времени панели и вертикаль строки прокрутки.
    // Плашка, уехавшая за край, не залезает на колонку заголовков и на соседнюю дорожку.
    let clip_area = ctx.frame.clips_at(row);
    // Пустая область (схлопнутая панель или дорожка за пределами вида) ничего не рисует.
    if clip_area.width() <= 0.0 || clip_area.height() <= 0.0 {
        return;
    }
    // Живописец плашек этой дорожки.
    let painter = ui.painter_at(clip_area);
    // Вертикальный отрезок плашки: дорожка минус отступы сверху и снизу.
    let top = row.min.y + CLIP_VERTICAL_INSET_PX;
    let bottom = (row.max.y - CLIP_VERTICAL_INSET_PX).max(top);
    // Клипы дорожки: соседей берём прямо из списка документа, без промежуточного набора.
    let clips = track.clips();
    let only_masks = ctx.document.hidden_mattes();
    let only_particles = ctx.document.particle_clips();
    let obstacles = ctx.document.particle_obstacles();
    // Идентификатор клипа, за который тянет пользователь: он ведёт жест, даже уехав из вида.
    let speed_dragged = state.timeline.speed_line.drag().map(|drag| drag.clip);
    let volume_dragged = state.timeline.sound_hand.line().map(|drag| drag.clip);
    let dragged = state
        .timeline
        .drag()
        .map(|drag| drag.primary())
        .or(speed_dragged)
        .or(volume_dragged);
    // Индекс пропускает невидимые интервалы, включая короткие клипы под длинным оверлеем.
    // Ведущий клип жеста добавляется отдельно, не расширяя окно на промежуточные плашки.
    let window = visible_clips(track, ctx.frame, ctx.view, clip_area, dragged);
    // Рисуем и обслуживаем каждую плашку видимого окна.
    for index in window {
        // Клип, чья плашка рисуется и обслуживается.
        let clip = &clips[index];
        // Координаты плашки считаются тем же окном времени, что у линейки.
        let visual = visual_range(ctx.frame, ctx.view, clip, clip_area);
        // Плашка целиком за пределами вида: рисовать нечего. Ведущий жест клип остаётся
        // в обработке: иначе, уехав за край, он перестал бы следовать за курсором.
        if (visual.max < clip_area.min.x || visual.min > clip_area.max.x)
            && dragged != Some(clip.id())
        {
            continue;
        }
        // Свободное место слева: от конца предыдущего клипа до начала этого.
        let free_left = free_space_before(index, clips, ctx.frame, ctx.view, clip_area);
        // Свободное место справа: от конца этого клипа до начала следующего.
        let free_right = free_space_after(index, clips, ctx.frame, ctx.view, clip_area);
        // Зона клика может быть шире плашки, но не залезает на соседей.
        let hit = ctx.frame.clip_hit_range(visual, free_left, free_right);
        // Прямоугольник плашки: по вертикали дорожка минус отступы.
        let rect = Rect::from_x_y_ranges(visual, Rangef::new(top, bottom));
        // Клип может сменить дорожку в середине жеста. ID не зависит от row_ui,
        // иначе egui потеряет dragged/drag_stopped после первой команды переезда.
        let widget = egui::Id::new(("timeline_clip", clip.id()));
        let onward = Onward::from_here(ui);
        volume_line::pass_sideways_drag(ui, state, clip, widget);
        // Отклик клипа: клик, перетаскивание, наведение и фокус приходят от egui.
        let response = ui.interact(
            Rect::from_x_y_ranges(hit, Rangef::new(top, bottom)),
            widget,
            // Клик и перетаскивание сразу: порог отличает перетаскивание от клика по движению.
            Sense::click_and_drag(),
        );
        // Отметка выбора приходит от модели состояния интерфейса.
        let selection = Selection::of(state.is_clip_selected(clip.id()));
        let sign = former_marks::sign_of(&painter, rect, (&**ctx.document, clip), ctx.config);
        // Рисуем плашку в её настоящих координатах.
        clip_chip(
            &painter,
            rect,
            ClipChipParams {
                clip,
                // Цвет плашки по типу дорожки: видео, текст или звук.
                fill: clip_color(track.kind(), clip, ctx.config),
                config: ctx.config,
                track: presence_of(track, ctx.document),
                sign: sign.as_ref().map(|sign| sign.place),
                inside: clip
                    .is_group()
                    .then(|| ctx.document.members_of(clip.id()).len()),
                shown_as: if only_masks.contains(&clip.id()) {
                    ShownAs::Mask
                } else if only_particles.contains(&clip.id()) {
                    ShownAs::Particle
                } else if obstacles.contains(&clip.id()) {
                    ShownAs::Obstacle
                } else {
                    ShownAs::Itself
                },
            },
            clip_chip_state(&response, selection),
            |painter, body| {
                // Плашка обрезана краем панели, а начинке нужна вся длина клипа: по ней
                // считается, какой момент материала под какой точкой.
                let length = full_range(ctx.frame, ctx.view, clip);
                let body = Rect::from_x_y_ranges(length, body.y_range());
                let content = ClipBody {
                    clip,
                    track: track.id(),
                    document: ctx.document,
                    visuals: ctx.visuals,
                    theme: &ctx.config.theme,
                };
                content.paint(painter, body);
            },
        );
        // Точки громкости стоят на самой линии, второй раз отмечать их незачем.
        let on_line = (volume_line::has_line(clip) && !state.timeline.speed_line.is_shown())
            .then_some(KeyframeParameter::Style(StyleParameter::Volume));
        keyframes::paint_marks(&painter, rect, clip, on_line, &ctx.config.theme);
        let place = (ctx.frame, ctx.view);
        let owner = (ctx.document, clip);
        fall_marks::paint(&painter, rect, place, owner, &ctx.config.theme);
        if track.locked() {
            draw_lock_hatch(&painter, rect, &ctx.config.theme);
        }
        let mut edge = rect;
        if let Some(mark) = state.variants.mark_of(clip.id()) {
            variant_marks::paint(&painter, rect, mark, ctx.config);
            // Указанное обводят вокруг отметки: обе рамки одного цвета и друг на друге слились бы.
            edge = variant_marks::around(rect, ctx.config);
        }
        if let Some((name, key)) = state.pointing.at_clip(clip.id()) {
            let key = key.map(|key| ctx.frame.screen_x(ctx.view, clip.key_on_timeline(key.at)));
            pointing_marks::around_clip(&painter, edge, name, key, ctx.config);
        }
        if let Some(sign) = sign {
            former_marks::show(ui, &painter, sign, (&**ctx.document, clip), ctx.config);
        }
        // Полосы захвата видны там, где пользователь может взяться за край.
        draw_edge_handles(&painter, rect, &response, ctx.config);
        // Рамка выделения отмечает клип, которого коснулась, — прямо во время рисования.
        collect_marquee_hit(state, rect, clip.id(), marquee_hits);
        // Начинаем жест: за тело плашки тянут клип, за край — обрезку.
        if response.drag_started() {
            // Точка нажатия, а не текущее положение курсора: на кадре начала перетаскивания
            // курсор уже сдвинулся, и по нему нельзя решать, за что взялся пользователь.
            let origin = press_point(&response, rect);
            // Стартовые значения берём из текущего положения клипа в документе.
            let grab = grab_at(hit.min, hit.max, origin.x);
            // Время под курсором считает общее окно времени.
            let pointer_time = ctx.frame.time_at_screen_x(ctx.view, origin.x);
            // Жест начинается только по настоящему вводу.
            let started = match fine_trim::kind_at(&ctx, state, clip, grab, &response) {
                Some(kind) => fine_trim::begin(&ctx, state, clip.id(), kind, pointer_time),
                None => gesture::begin_move(
                    state,
                    ctx.view,
                    ctx.document,
                    clip.id(),
                    grab,
                    pointer_time,
                    ctx.modes,
                ),
            };
            if started {
                // Открываем транзакцию: все команды жеста войдут в одну запись истории.
                actions.push(EditorAction::BeginGesture.into());
            }
        }
        // Ведём жест, пока он открыт и тянется именно эта плашка.
        if state.timeline.drag().is_some() && (response.dragged() || response.drag_stopped()) {
            // Полное положение курсора нужно и времени, и номеру дорожки.
            let pointer = response
                .interact_pointer_pos()
                // Отпускание без положения берёт последнее известное место плашки.
                .unwrap_or(rect.center());
            // Время под курсором переводит то же окно времени, что и всё остальное.
            let pointer_time = ctx.frame.time_at_screen_x(ctx.view, pointer.x);
            // Дорожка под курсором: по ней считается вертикальный сдвиг группы.
            let target_track = ctx.rows.row_under(pointer.y);
            // Считаем предпросмотр и решаем, что отправить документу.
            match gesture::advance(
                state,
                ctx.before_drag,
                ctx.view,
                pointer_time,
                target_track,
                ctx.modes,
            ) {
                // Движение изменило положение: документ получает команды жеста.
                DragStep::Commands(commands) => {
                    actions.extend(commands.into_iter().map(TimelineAction::from))
                }
                // Место занято: монтаж возвращается к прежнему, а плашка показывает конфликт.
                DragStep::Blocked => {
                    if state
                        .timeline
                        .drag_mut()
                        .is_some_and(TimelineDrag::withdraw)
                    {
                        actions.push(EditorAction::PreviewNothing.into());
                    }
                }
                DragStep::Idle => {}
            }
        }
        // Отпускание заканчивает жест: одну запись истории даёт подтверждение.
        if response.drag_stopped() {
            // Решение о завершении зависит от того, дошла ли правка до документа.
            let end = match state.timeline.drag().map(|drag| drag.is_placeable()) {
                // Правка дошла до документа или завершится созданием дорожки: подтверждаем.
                Some(true) => DragEnd::Commit,
                // Правка не дошла: документ не менялся, подтверждать нечего.
                Some(false) => DragEnd::NothingToKeep,
                // Жест уже закрыт снаружи.
                None => DragEnd::NothingToKeep,
            };
            // Применяем решение и объясняем причину отказа, если она есть.
            let finished = gesture::finish(state, end);
            // Действия жеста уходят владельцу документа.
            actions.extend(finished.actions.into_iter().map(TimelineAction::from));
            // Причина отказа модели объясняется словами: молчание здесь было бы потерей ввода.
            if let Some(error) = finished.refusal {
                // Текст причины сочиняет слой надписей, а не панель.
                state.notify(crate::ui::notices::command_error_text(
                    &crate::editor::CommandError::Clip(error),
                ));
            }
        }
        // Обычный клик меняет выделение; разрез инструментом остаётся на месте.
        groups::show_arrow(ui, &ctx, clip, rect.intersect(clip_area), actions);
        handle_clip_click(&ctx, state, actions, clip, &response);
        blade::show_guide(ui, &ctx, state, &response, rect);
        let selecting = state.timeline.tool == TimelineTool::Select;
        if state.timeline.speed_line.is_shown() {
            // Ручки появления и исчезновения мешали бы взяться за линию.
            let untouchable = track.locked() || !selecting;
            speed_line::show(ui, &ctx, state, clip, (rect, untouchable), actions);
        } else {
            let editable = selecting && !track.locked();
            let access = if editable {
                volume_line::LineAccess::Editable
            } else {
                volume_line::LineAccess::ViewOnly
            };
            let on_line = |line: &Response, state: &mut UiState, actions: &mut Vec<_>| {
                select_and_open_menu(&ctx, state, clip, line, actions);
            };
            let line = VolumeLineView::new(&ctx, clip, (rect, access));
            line.show_line(ui, state, actions, on_line);
            // У силы нет ни картинки, ни звука: проявлять нечего.
            if editable && !clip.is_force() {
                fade_handles::show(ui, &ctx, clip, rect, actions);
            }
            // Точки лежат поверх ручек: иначе у края клипа до них было бы не добраться.
            line.show_points(ui, state, actions);
        }
        fine_trim::show_cursor(&ctx, state, clip, hit, &response);
        open_menu(&ctx, state, clip, &response, actions);
        onward.belongs_to(ui, [protocol::ObjectId::Clip(clip.id().value())]);
    }
}

/// Щелчок по линии громкости — это щелчок по клипу, на котором она лежит.
fn select_and_open_menu(
    ctx: &ClipsContext<'_>,
    state: &mut UiState,
    clip: &Clip,
    line: &Response,
    actions: &mut Vec<TimelineAction>,
) {
    // Двойной щелчок уже поставил на линии точку, второй раз выделять клип незачем.
    if line.clicked() && !line.was_double_clicked() {
        choose(ctx, state, clip, line);
    }
    open_menu(ctx, state, clip, line, actions);
}

fn open_menu(
    ctx: &ClipsContext<'_>,
    state: &mut UiState,
    clip: &Clip,
    response: &Response,
    actions: &mut Vec<TimelineAction>,
) {
    // Правый клик сначала адресует конкретный ClipId, а уже затем открывает меню. Поэтому
    // действие не попадает в старое выделение, даже если меню показывается на другом клипе.
    if response.clicked_by(PointerButton::Secondary) {
        gesture::hold_clip(state, ctx.document, clip.id(), ctx.modes.linked);
    }
    let selected = state.selection().clips();
    clip_menu::show(response, *ctx, (clip, selected), actions);
}

// Рисуем предпросмотр активного жеста поверх плашек.
pub fn draw_preview(
    // Живописец панели: предпросмотр не привязан к одной дорожке.
    painter: &Painter,
    // Всё, что нужно клипам: геометрия, документ и конфиг.
    ctx: ClipsContext<'_>,
    // Состояние интерфейса: активный жест с предпросмотром.
    state: &UiState,
) {
    // Без активного жеста предпросмотра нет.
    let Some(drag) = state.timeline.drag() else {
        // Рисовать нечего.
        return;
    };
    // Разбираем вид жеста: перемещение показывает тень, обрезка — направляющую.
    match drag.kind() {
        // Перемещение: тень встаёт на места из плана.
        DragKind::Move => {
            for row in drag.pending_track().into_iter().flat_map(|new| &new.rows) {
                draw_new_track(painter, &ctx, row);
            }
            // Перебираем места, посчитанные планом.
            for placement in drag.preview() {
                // Клип нужен для длительности тени.
                let Some(clip) = ctx.document.clip(placement.clip) else {
                    // Клипа больше нет: тень рисовать не для чего.
                    continue;
                };
                // Вертикаль берётся у дорожки, на которую клип встанет.
                let Some(row) = ctx.rows.span(track_index_of(ctx.document, placement.track)) else {
                    // Дорожки нет в раскладке: предпросмотр некуда поставить.
                    continue;
                };
                // Горизонталь считается тем же окном времени, что и настоящая плашка.
                let left = ctx.frame.screen_x(ctx.view, placement.start);
                let right = ctx.frame.screen_x(
                    ctx.view,
                    crate::model::time::Time::from_ticks(
                        placement
                            .start
                            .ticks()
                            .saturating_add(clip.timeline().duration().ticks()),
                    ),
                );
                // Прямоугольник тени повторяет место будущей плашки.
                let rect = Rect::from_x_y_ranges(
                    Rangef::new(left, right.max(left + 1.0)),
                    Rangef::new(
                        row.min + CLIP_VERTICAL_INSET_PX,
                        row.max - CLIP_VERTICAL_INSET_PX,
                    ),
                );
                // Цвет тени повторяет цвет дорожки, но полупрозрачно: это ещё не документ.
                let kind = ctx
                    .rows
                    .kind(track_index_of(ctx.document, placement.track))
                    .unwrap_or(TrackKind::Video);
                let fill = clip_color(kind, clip, ctx.config);
                // Рисуем тень перемещения.
                draw_ghost(painter, rect, fill, drag.conflict(), ctx.config);
            }
        }
        // Обрезка: направляющая показывает новое положение края.
        DragKind::Fine(trim) => fine_trim::draw(painter, &ctx, drag, trim),
        DragKind::Trim { .. } => {
            // Положение края считает жест: он помнит точку нажатия и сдвиг.
            let shift = drag.time_shift();
            // Новое положение края на таймлайне.
            let at = drag.trim_target(shift);
            // Горизонталь края считается общим окном времени.
            let x = ctx.frame.screen_x(ctx.view, at);
            // Направляющая идёт по всей высоте дорожек.
            let span = ctx.frame.playhead_span();
            // Цвет направляющей: красный у конфликта, бирюзовый у свободного края.
            let color = match drag.conflict() {
                // Сосед мешает: край встал бы на него.
                Some(_) => ctx.config.theme.conflict,
                // Место свободно: край можно двигать.
                None => ctx.config.theme.accent,
            };
            // Рисуем направляющую обрезки.
            painter.line_segment(
                [Pos2::new(x, span.min), Pos2::new(x, span.max)],
                Stroke::new(TRIM_GUIDE_WIDTH, color),
            );
        }
    }
}

// Рисуем рамку выделения поверх дорожек.
pub fn draw_marquee(
    // Живописец области дорожек.
    painter: &Painter,
    // Конфиг с цветом акцента.
    config: &AppConfig,
    // Состояние интерфейса: рамка живёт в таймлайне.
    state: &UiState,
) {
    // Без рамки рисовать нечего.
    let Some(marquee) = state.timeline.marquee() else {
        // Рамка не нарисована.
        return;
    };
    // Берём границы рамки в порядке сторон.
    let bounds = marquee.bounds();
    // Вырожденная рамка ничего не выделяет и не рисуется.
    if !bounds.is_meaningful(gesture::MIN_MARQUEE_PX) {
        // Показывать нечего.
        return;
    }
    // Собираем прямоугольник рамки.
    let rect = Rect::from_min_max(
        Pos2::new(bounds.min_x, bounds.min_y),
        Pos2::new(bounds.max_x, bounds.max_y),
    );
    // Заливка полупрозрачная: под рамкой видно, что именно выделяется.
    painter.rect_filled(
        rect,
        0.0,
        config.theme.accent.gamma_multiply(MARQUEE_FILL_ALPHA),
    );
    // Границы рамки заметны и на тёмном фоне, и поверх плашек.
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(MARQUEE_STROKE_WIDTH, config.theme.accent),
        egui::StrokeKind::Inside,
    );
}

// Обрабатываем клик по клипу: выделение или разрез в позиции плейхеда.
fn handle_clip_click(
    // Всё, что нужно клипам: документ и режим связи.
    ctx: &ClipsContext<'_>,
    // Состояние интерфейса: выделение и инструмент.
    state: &mut UiState,
    // Действия кадра.
    actions: &mut Vec<TimelineAction>,
    // Клип, по которому кликнули.
    clip: &Clip,
    // Отклик плашки.
    response: &Response,
) {
    // Объявляем плашку программе чтения с экрана и вешаем подсказку с границами клипа.
    // Подпись нужна всегда: она объясняет и выбранность, и границы материала.
    let selection = Selection::of(state.is_clip_selected(clip.id()));
    announce_clip_chip(response, clip, selection);
    let response = &response.clone().leads_to(match state.timeline.tool {
        TimelineTool::Select => &["clip.move", "clip.trim", "clip.move_to_new_track"],
        TimelineTool::Split => &["clip.split"],
        TimelineTool::Trim => &["timeline.fine_trim"],
    });
    // Дальше нас интересует только настоящий клик.
    if !response.clicked() {
        return;
    }
    // Инструмент разреза срабатывает по конкретному клипу в позиции плейхеда.
    if state.timeline.tool == TimelineTool::Split {
        // Лезвие режет там, куда нажали, и остаётся в руке; с Shift — сквозь все дорожки.
        if let Some(cut) = blade::cut_under(ctx, state, response) {
            actions.push(EditorAction::Command(cut.command(ctx, clip)).into());
        }
        return;
    }
    if response.was_double_clicked() && clip.compound().is_some() {
        actions.push(TimelineAction::OpenCompoundClip(clip.id()));
        return;
    }
    choose(ctx, state, clip, response);
}

/// Щелчок выделяет клип, с модификатором — добавляет его к выделению или убирает оттуда.
fn choose(ctx: &ClipsContext<'_>, state: &mut UiState, clip: &Clip, response: &Response) {
    let modifiers = response.ctx.input(hand_modifiers);
    let choice = if modifiers.shift || modifiers.command || modifiers.ctrl {
        ClipChoice::Toggle
    } else {
        ClipChoice::Only
    };
    gesture::choose_clip(state, ctx.document, clip.id(), ctx.modes.linked, choice);
}

// Рисуем полосы захвата у краёв плашки: за них клип обрезают.
//
// Полосы видны только у плашки под курсором: постоянно рисовать их на всех клипах значило бы
// зашумить таймлайн. Курсор при этом меняется на «изменить ширину», чтобы намерение было видно.
fn draw_edge_handles(
    // Живописец дорожки.
    painter: &Painter,
    // Прямоугольник плашки.
    rect: Rect,
    // Отклик плашки: наведение и место курсора.
    response: &Response,
    // Конфиг с цветом акцента.
    config: &AppConfig,
) {
    // Без наведения и без активного жеста полосы не нужны.
    if !response.hovered() && !response.dragged() {
        // Плашка в покое: полосы не рисуются.
        return;
    }
    // Ширина зоны края считается от ширины плашки: у короткой плашки она уже.
    let edge = edge_grab_width(rect.width());
    // Нулевая зона означает, что краёв у плашки нет.
    if edge <= 0.0 {
        // Полосы рисовать негде.
        return;
    }
    // Считаем, за что именно взялся бы пользователь в текущем положении курсора.
    let pointer = response
        .hover_pos()
        .or(response.interact_pointer_pos())
        .unwrap_or(rect.center())
        .x;
    // Показываем ту полосу, в которую целится курсор.
    match grab_at(rect.min.x, rect.max.x, pointer) {
        // Взялись за левый край: подсвечиваем его.
        ClipGrab::Edge(crate::model::project::ClipEdge::Start) => {
            draw_edge_handle(painter, rect, true, config);
        }
        // Взялись за правый край: подсвечиваем его.
        ClipGrab::Edge(crate::model::project::ClipEdge::End) => {
            draw_edge_handle(painter, rect, false, config);
        }
        // Взялись за тело: подсвечиваем оба края как подсказку.
        ClipGrab::Body => {
            // Левая полоса.
            draw_edge_handle(painter, rect, true, config);
            // Правая полоса.
            draw_edge_handle(painter, rect, false, config);
        }
    }
    // Курсор «изменить ширину» показывает, что край тянется.
    if matches!(grab_at(rect.min.x, rect.max.x, pointer), ClipGrab::Edge(_)) {
        // Меняем вид курсора на время наведения.
        response.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
}

// Рисуем одну полосу захвата у края плашки.
fn draw_edge_handle(
    // Живописец дорожки.
    painter: &Painter,
    // Прямоугольник плашки.
    rect: Rect,
    // Левая это полоса или правая.
    left_side: bool,
    // Конфиг с цветом акцента.
    config: &AppConfig,
) {
    // Полоса стоит вплотную к своему краю плашки.
    let x = if left_side {
        // Левый край.
        rect.min.x + EDGE_HANDLE_WIDTH_PX / 2.0
    } else {
        // Правый край.
        rect.max.x - EDGE_HANDLE_WIDTH_PX / 2.0
    };
    // Полоса идёт по вертикали плашки с небольшим отступом.
    let span = Rangef::new(rect.min.y + 3.0, rect.max.y - 3.0);
    // Рисуем светлую полосу: она видна на любом цвете дорожки.
    painter.line_segment(
        [Pos2::new(x, span.min), Pos2::new(x, span.max)],
        Stroke::new(EDGE_HANDLE_WIDTH_PX, config.theme.text_primary),
    );
}

/// Линия на месте новой дорожки: она появится здесь, если отпустить клипы.
fn draw_new_track(painter: &Painter, ctx: &ClipsContext<'_>, new: &NewRow) {
    let tracks = ctx.document.tracks();
    let edge = match new.place {
        NewTrackPlace::Above(neighbour) => ctx
            .rows
            .span(track_index_of(ctx.document, neighbour))
            .map(|row| row.min),
        NewTrackPlace::Bottom => tracks
            .len()
            .checked_sub(1)
            .and_then(|last| ctx.rows.span(last))
            .map(|row| row.max),
    };
    let Some(edge) = edge else {
        return;
    };
    let mut corner: Option<Pos2> = None;
    for (clip, start) in &new.clips {
        let Some(length) = ctx.document.clip(*clip).map(Clip::duration) else {
            continue;
        };
        let end = Time::from_ticks(start.ticks().saturating_add(length.ticks()));
        let line = Rect::from_x_y_ranges(
            Rangef::new(
                ctx.frame.screen_x(ctx.view, *start),
                ctx.frame.screen_x(ctx.view, end),
            ),
            Rangef::new(edge, edge + NEW_TRACK_LINE_PX),
        );
        painter.rect_filled(line, 2.0, ctx.config.theme.accent);
        let below = line.left_bottom() + egui::vec2(4.0, 3.0);
        corner = Some(corner.map_or(
            below,
            |known| if known.x <= below.x { known } else { below },
        ));
    }
    let Some(corner) = corner else {
        return;
    };
    let label = painter.layout_no_wrap(
        "New track".to_owned(),
        egui::FontId::proportional(10.5),
        ctx.config.theme.text_primary,
    );
    let backing = Rect::from_min_size(corner, label.size()).expand(2.0);
    painter.rect_filled(backing, 2.0, ctx.config.theme.overlay_bg);
    painter.galley(corner, label, ctx.config.theme.overlay_text);
}

/// Толщина линии на месте новой дорожки.
const NEW_TRACK_LINE_PX: f32 = 4.0;

fn presence_of(track: &Track, document: &Project) -> TrackPresence {
    let silenced = match track.kind() {
        TrackKind::Audio => !document.shapes_sound(track, document.tracks()),
        TrackKind::Video | TrackKind::Text => !track.visible(),
    };
    if silenced {
        TrackPresence::Silenced
    } else {
        TrackPresence::Active
    }
}

/// Косая штриховка запертой дорожки: видно, что клип не сдвинется, ещё до попытки.
fn draw_lock_hatch(painter: &Painter, rect: Rect, theme: &AppTheme) {
    let visible = painter.clip_rect().intersect(rect);
    if !visible.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(visible);
    let stroke = Stroke::new(1.0, theme.lock_hatch);
    // Штрихи привязаны к клипу, а не к окну: при прокрутке узор едет вместе с ним.
    let slant = rect.height();
    let first = ((visible.left() - rect.left() - slant) / LOCK_HATCH_STEP_PX).floor();
    let mut x = rect.left() + first * LOCK_HATCH_STEP_PX;
    while x < visible.right() {
        let from = Pos2::new(x, rect.bottom());
        painter.line_segment([from, from + egui::vec2(slant, -slant)], stroke);
        x += LOCK_HATCH_STEP_PX;
    }
}

/// Расстояние между штрихами запертой дорожки.
const LOCK_HATCH_STEP_PX: f32 = 8.0;

// Рисуем тень перемещения: будущее место клипа.
fn draw_ghost(
    // Живописец панели.
    painter: &Painter,
    // Место будущей плашки.
    rect: Rect,
    // Цвет дорожки, по которой клип едет.
    fill: Color32,
    // Клип, который мешает правке.
    conflict: Option<ClipId>,
    // Конфиг с цветом конфликта.
    config: &AppConfig,
) {
    // Тень сдвинута от плашки: видно, что это предпросмотр, а не сам клип.
    let shadow = rect.translate(egui::vec2(0.0, DRAG_SHADOW_OFFSET_PX));
    // Заливка полупрозрачная: под тенью видно, что стоит на этом месте сейчас.
    painter.rect_filled(shadow, 6.0, fill.gamma_multiply(DRAG_SHADOW_ALPHA));
    // Обводка тени называет конфликт: красная у занятого места, светлая у свободного.
    let color = match conflict {
        // Место занято: правка не пройдёт.
        Some(_) => config.theme.conflict,
        // Место свободно.
        None => config.theme.text_primary,
    };
    // Рисуем рамку тени.
    painter.rect_stroke(
        shadow,
        6.0,
        Stroke::new(1.5, color),
        egui::StrokeKind::Inside,
    );
}

// Отмечаем клип, которого коснулась рамка выделения.
fn collect_marquee_hit(
    // Состояние интерфейса: рамка выделения.
    state: &UiState,
    // Прямоугольник плашки.
    rect: Rect,
    // Клип, чей прямоугольник проверяется.
    clip: ClipId,
    // Клипы, которых коснулась рамка.
    hits: &mut Vec<ClipId>,
) {
    // Без рамки отмечать нечего.
    let Some(marquee) = state.timeline.marquee() else {
        // Рамки нет: выделение не меняется.
        return;
    };
    // Вырожденная рамка ничего не выделяет: это клик по пустому месту.
    if !marquee.bounds().is_meaningful(gesture::MIN_MARQUEE_PX) {
        // Пока рамка мала, выделять нечего.
        return;
    }
    // Клип считается задетым, если рамка коснулась его плашки.
    if marquee
        .bounds()
        .touches(rect.min.x, rect.min.y, rect.max.x, rect.max.y)
    {
        // Запоминаем клип: выделение применит панель после обхода дорожек.
        hits.push(clip);
    }
}

// Отдаём номер дорожки в списке отображения по её идентификатору.
fn track_index_of(
    // Документ проекта.
    document: &Project,
    // Дорожка, чей номер нужен.
    track: crate::model::ids::TrackId,
) -> usize {
    // Номер дорожки — её место в списке отображения.
    document
        .tracks()
        .iter()
        .position(|existing| existing.id() == track)
        // Дорожки нет в документе: предпросмотр встанет на первую строку.
        .unwrap_or(0)
}

// Отдаём точку нажатия: начало жеста, а не текущее положение курсора.
//
// На кадре начала перетаскивания egui сообщает уже сдвинутый курсор, поэтому решение
// «за край или за тело» и точка отсчёта сдвига берутся из места нажатия. Оно же не даёт
// предпросмотру накопить погрешность: сдвиг считается от нажатия, а не от прошлого кадра.
fn press_point(
    // Отклик плашки.
    response: &Response,
    // Прямоугольник плашки: запасной вариант, если место нажатия неизвестно.
    rect: Rect,
) -> Pos2 {
    // Место нажатия знает состояние указателя.
    response
        .ctx
        .input(|input| input.pointer.press_origin())
        // Положение указателя во время перетаскивания.
        .or(response.interact_pointer_pos())
        // Середина плашки как запасной вариант.
        .unwrap_or(rect.center())
}

// Выбираем цвет клипа по типу дорожки из темы.
pub fn clip_color(kind: TrackKind, clip: &Clip, config: &AppConfig) -> Color32 {
    if clip.is_adjustment() {
        return config.theme.clip_layer;
    }
    if clip.shape().is_some() || clip.simulation().is_some() || clip.is_matter() {
        return config.theme.clip_shape;
    }
    if clip.is_group() {
        return config.theme.clip_compound;
    }
    if clip.compound().is_some() && kind != TrackKind::Audio {
        return config.theme.clip_compound;
    }
    // Каждому типу дорожки соответствует свой цвет клипа.
    match kind {
        TrackKind::Video => config.theme.clip_video,
        TrackKind::Text => config.theme.clip_text,
        TrackKind::Audio => config.theme.clip_audio,
    }
}
