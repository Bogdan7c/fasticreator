//! Дорожки таймлайна: прокрутка, заголовки дорожек и линия плейхеда.
//!
//! Клипы больше не идут цепочкой элементов раскладки: место каждой плашки считается из времени
//! клипа и общего окна времени ([`TimelineView`]). Их рисует и обслуживает [`super::clips`], а здесь
//! живёт всё, что относится к дорожке целиком: прокрутка, заголовок и плейхед.
//!
//! Дорожки прокручиваются только по вертикали — это и есть закрепление колонки заголовков
//! по горизонтали: её координата не зависит от прокрутки. Высота строки берётся из конфига,
//! поэтому строки идут вплотную, а их раскладку знает [`TrackRows`] — по ней перетаскивание
//! понимает, на какую дорожку попадёт клип.

// Импортируем прямоугольник, границы, прокрутку и контекст панели.
use crate::model::knowledge::KnownProject;
use crate::widgets::deed;
use crate::widgets::hand::hand_modifiers;
use egui::style::ScrollAnimation;
use egui::{Id, Pos2, Rangef, Rect, ScrollArea, Sense, Ui, Vec2};

use super::groups;
use crate::config::{AppConfig, AppTheme};
use crate::model::ids::ClipId;
use crate::model::project::{LinkPolicy, Project, Track};
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::drag::DragKind;
use crate::state::last_choice::LastChoice;
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::ui::timeline::TimelineAction;
use crate::ui::timeline::clip_body::ClipVisuals;
use crate::ui::timeline::clips::{self, ClipsContext};
use crate::ui::timeline::gesture::{self, EditModes};
use crate::ui::timeline::object_lanes::ObjectLanes;
use crate::ui::timeline::rows::{self, TrackRows};
use crate::ui::timeline::{drop_creative, drop_media};
use crate::ui::timeline::{track_header, transitions, voice_take};

// Ключ вертикальной прокрутки дорожек: он помнит положение прокрутки между кадрами.
const TRACKS_SCROLL_ID: &str = "timeline_tracks";
// Ключ фона под дорожками: за него берутся, когда рисуют рамку выделения.
const TRACKS_BACKGROUND_ID: &str = "timeline_tracks_background";
// Ключ строки дорожки: он вместе с идентификатором дорожки даёт устойчивый контекст строки.
const TRACK_ROW_ID_SALT: &str = "timeline_track_row";
/// Просвет между полосами соседних дорожек, с каждой стороны.
const LANE_GAP_PX: f32 = 1.0;

// Что панель узнала о вводе при обходе дорожек: нужно для рамки выделения.
#[derive(Debug, Default)]
struct TracksInput {
    // Клипы, которых коснулась рамка выделения.
    marquee_hits: Vec<ClipId>,
    // Рамка сейчас тянется: ввод пришёл от фона дорожек.
    marquee_dragging: bool,
}

/// Документ на экране и тот, от которого считается перетаскивание.
#[derive(Clone, Copy)]
pub struct Documents<'a> {
    pub shown: &'a KnownProject<'a>,
    pub before_drag: &'a Project,
}

/// Прокручивает к дорожке инструмента, чья сетка нот только что раскрылась: она отнимает место снизу, где новый клип и стоит.
fn show_unseen(
    content: &Ui,
    frame: TimelineFrame,
    state: &mut UiState,
    document: &Project,
    rows: TrackRows<'_>,
) {
    let Some(clip) = state.timeline.notes.take_unseen() else {
        return;
    };
    let mut tracks = document.tracks().iter();
    let row = tracks.position(|track| track.clip(clip).is_some());
    if let Some(span) = row.and_then(|row| rows.span(row)) {
        let place = Rect::from_x_y_ranges(frame.tracks().x_range(), span);
        content.scroll_to_rect_animation(place, None, ScrollAnimation::none());
        // Сдвиг виден со следующего кадра, а рука уже отпустила мышь.
        content.ctx().request_repaint();
    }
}

// Рисуем дорожки: заголовки, клипы и линию плейхеда.
pub fn show(
    // Место отрисовки: полоса тела целиком.
    ui: &mut Ui,
    // Области кадра и видимое окно времени: вместе они переводят время в пиксели.
    (frame, view): (TimelineFrame, TimelineView),
    // Состояние интерфейса: выделение, инструмент и активный жест.
    state: &mut UiState,
    // Конфиг с высотами дорожек и цветами клипов.
    config: &AppConfig,
    documents: Documents<'_>,
    // Режимы монтажа кадра: прилипание, магнит и связь клипов.
    modes: EditModes,
    // Кадры и волны клипов.
    visuals: &dyn ClipVisuals,
) -> Vec<TimelineAction> {
    let Documents {
        shown: document,
        before_drag,
    } = documents;
    // Действия кадра: дорожки собирают их, а применяет владелец документа.
    let mut actions: Vec<TimelineAction> = Vec::new();
    // Ввод, собранный при обходе дорожек.
    let mut input = TracksInput::default();
    // Буфер накопленных высот строк живёт между кадрами: панель переиспользует его,
    // а не выделяет заново на каждой отрисовке большого документа.
    let mut row_offsets: Vec<f32> = Vec::new();
    // Прокрутка живёт строго в области дорожек: полоса линейки в неё не входит.
    // Иначе первая дорожка уезжала бы под линейку, и её нельзя было бы вернуть прокруткой.
    ui.scope_builder(egui::UiBuilder::new().max_rect(frame.tracks()), |ui| {
        // Дорожки прокручиваются только по вертикали: горизонталь задаёт окно времени.
        ScrollArea::vertical()
            // Постоянный ключ: положение прокрутки помнится между кадрами.
            .id_salt(TRACKS_SCROLL_ID)
            // Дорожки занимают отведённую область целиком: пустого места снизу не остаётся.
            .auto_shrink([false, false])
            // Места бывает мало: свой наименьший размер egui распирал бы панель с каждым кадром.
            .min_scrolled_height(0.0)
            // Видимую часть прокрутки панель знает изнутри: по ней выбираются строки
            // дорожек, попавшие в кадр. Дорожки за кадром не рисуются вовсе — иначе
            // проект на тысячу дорожек стоил бы панели столько же, сколько все они вместе.
            .show_viewport(ui, |content, viewport| {
                // Дорожки идут вплотную: зазор задавали бы интервалы раскладки, и высота
                // дорожки перестала бы совпадать с конфигом.
                content.spacing_mut().item_spacing.y = 0.0;
                // Верх содержимого прокрутки в экранных координатах: с него начинаются строки.
                let top = content.cursor().top();
                // Раскладку строк считает один владелец высот: строки, поиск строки под
                // курсором, видимые строки и предпросмотр перетаскивания пользуются ей же.
                rows::fill_row_offsets(
                    document.tracks(),
                    before_drag.tracks(),
                    config,
                    |track| groups::is_tucked_away(document, track),
                    &mut row_offsets,
                );
                let lanes = object_lanes(content, state, document);
                let room = lanes.as_ref().map(ObjectLanes::room);
                if let Some((row, height)) = room {
                    rows::make_room(&mut row_offsets, row, height);
                }
                let rows = TrackRows::new(document.tracks(), top, &row_offsets);
                let rows = room.map_or(rows, |(row, height)| rows.with_room(row, height));
                // Высота содержимого прокрутки задаётся суммой строк: полоса прокрутки
                // обязана знать про весь документ, даже если нарисованы только видимые строки.
                content.set_height(rows.total_height());
                show_unseen(content, frame, state, document, rows);
                // Всё, что нужно клипам: геометрия, документ и раскладка строк.
                let ctx = ClipsContext {
                    // Области кадра.
                    frame,
                    // Видимое окно времени.
                    view,
                    // Вертикальная раскладка дорожек.
                    rows,
                    visuals,
                    // Конфиг с высотами и цветами.
                    config,
                    // Документ проекта: только чтение.
                    document,
                    before_drag,
                    // Режимы монтажа: прилипание, магнит и связь действуют на жест.
                    modes,
                };
                follow_dragged_clip(content, state, frame.tracks().y_range());
                // Фон под дорожками принимает ввод рамки выделения.
                marquee_background(content, ctx, state, &mut input, &mut actions);
                // Перебираем только видимые дорожки: остальные не рисуются и не обслуживают ввод.
                let visible = rows.visible_rows(viewport.y_range());
                // Строка перетаскиваемого клипа обслуживается и за краем панели: иначе жест
                // замер бы на полпути и отпускание кнопки его не закончило бы.
                let held_row = dragged_row(document, state).filter(|row| !visible.contains(row));
                for index in visible.chain(held_row) {
                    // Строка дорожки: границы берутся из раскладки высот.
                    let Some(span) = rows.span(index) else {
                        // Раскладка не знает такой строки: дальше дорожки нет.
                        continue;
                    };
                    // Дорожка по номеру из документа.
                    let Some(track) = document.tracks().get(index) else {
                        // Номера расходятся с документом: рисовать нечего.
                        continue;
                    };
                    // Рисуем одну дорожку: заголовок слева и клипы по своим временам.
                    let whom = [protocol::ObjectId::Track(track.id().value())];
                    deed::about(content, whom, |content| {
                        show_track(content, ctx, state, track, span, &mut actions, &mut input);
                    });
                }
                if let Some(lanes) = &lanes {
                    let open = state.track_tool.open_object();
                    if let Some(open) = open {
                        state.see(LastChoice::Tracked(open));
                    }
                    lanes.show(content, ctx, open, &mut actions);
                }
                // Предпросмотр жеста рисуется поверх плашек, но под рамкой выделения.
                clips::draw_preview(&content.painter_at(frame.tracks()), ctx, state);
                if let Some(voice) = &state.voice {
                    voice_take::show(&content.painter_at(frame.tracks()), ctx, voice);
                }
                // Перенос карточки библиотеки: предпросмотр на кадре и команда на отпускании.
                drop_creative::show(content, ctx, state.player.playhead(), &mut actions);
                drop_media::show(
                    content,
                    drop_media::DropContext {
                        // Области кадра.
                        frame,
                        // Видимое окно времени.
                        view,
                        // Вертикальная раскладка дорожек.
                        rows,
                        // Документ проекта: только чтение.
                        document: ctx.document,
                        modes: ctx.modes,
                        playhead: state.player.playhead(),
                        theme: &config.theme,
                    },
                    &mut actions,
                );
                // Рамка выделения рисуется последней: она не часть документа.
                clips::draw_marquee(&content.painter_at(frame.tracks()), config, state);
            });
    });
    // Рамка применяется к выделению каждый кадр: пользователь видит, что попадёт в набор.
    if input.marquee_dragging {
        // Выделение получает клипы, которых коснулась рамка.
        let links = LinkPolicy::of(modes.linked);
        gesture::apply_marquee(state, document, &input.marquee_hits, links);
    }
    // Возвращаем действия кадра.
    actions
}

/// Строка, на которой сейчас лежит перетаскиваемый клип.
/// Полоски предметов выделенного клипа.
fn object_lanes<'a>(
    ui: &Ui,
    state: &mut UiState,
    document: &'a KnownProject<'a>,
) -> Option<ObjectLanes<'a>> {
    if !ui.input(|input| input.pointer.any_down()) {
        let selected = document.sole_subject(state.selection().clips());
        state.timeline.show_lanes_of(selected.map(|clip| clip.id()));
    }
    ObjectLanes::of(document, state)
}

fn dragged_row(document: &Project, state: &UiState) -> Option<usize> {
    let clip = state.timeline.drag()?.primary();
    document
        .tracks()
        .iter()
        .position(|track| track.clip(clip).is_some())
}

/// Везёт дорожки за клипом, который подтащили к верху или низу панели.
///
/// Обрезке это не нужно: край клипа по дорожкам не ходит.
fn follow_dragged_clip(content: &Ui, state: &UiState, shown: Rangef) {
    let moving = state
        .timeline
        .drag()
        .is_some_and(|drag| matches!(drag.kind(), DragKind::Move));
    let hand = content.input(|input| input.pointer.press_origin().zip(input.pointer.latest_pos()));
    let Some((pressed, pointer)) = hand.filter(|_| moving) else {
        return;
    };
    let step = super::autoscroll_step(pressed.y, pointer.y, shown);
    if step != 0.0 {
        // egui двигает содержимое, а не окно: вниз по дорожкам — значит содержимое вверх.
        content.scroll_with_delta_animation(Vec2::new(0.0, -step), ScrollAnimation::none());
        content.ctx().request_repaint();
    }
}

// Фон под дорожками: за пустое место берутся, когда рисуют рамку выделения.
fn marquee_background(
    // Контекст содержимого прокрутки.
    ui: &mut Ui,
    // Всё, что нужно клипам: геометрия, документ и раскладка строк.
    ctx: ClipsContext<'_>,
    // Состояние интерфейса: рамка выделения.
    state: &mut UiState,
    // Ввод, собранный при обходе дорожек.
    input: &mut TracksInput,
    actions: &mut Vec<TimelineAction>,
) {
    // Фон занимает область времени по всей высоте содержимого прокрутки.
    let area = Rect::from_x_y_ranges(
        ctx.frame.clips_x(),
        Rangef::new(
            // Верх берём у первой строки, если дорожек нет — у верха области дорожек.
            ctx.rows
                .span(0)
                .map(|span| span.min)
                .unwrap_or(ctx.frame.tracks().min.y),
            // Низ не короче видимой части панели: рамку можно начать и под последней дорожкой.
            (ctx.frame.tracks().min.y + ctx.rows.total_height()).max(ctx.frame.tracks().max.y),
        ),
    );
    // Ввод фона принимается без занятия места в раскладке: место уже поделено дорожками.
    let response = ui.interact(
        area,
        ui.make_persistent_id(TRACKS_BACKGROUND_ID),
        Sense::click_and_drag(),
    );
    // Клик по пустому месту снимает выделение: другого способа снять его мышью нет.
    super::clip_menu::show_background(&response, ctx, actions);
    if response.clicked() {
        // Снимаем выделение полностью.
        state.clear_selection();
    }
    // Начало рисования рамки: за пустое место тянут выделение.
    if response.drag_started() {
        // Модификаторы клавиатуры добавляют клипы к текущему выделению.
        let modifiers = response.ctx.input(hand_modifiers);
        let additive = modifiers.shift || modifiers.command || modifiers.ctrl;
        // Первый угол рамки — точка нажатия, а не текущее положение курсора: на кадре начала
        // перетаскивания курсор уже сдвинулся, и рамка выродилась бы в точку.
        let origin = response
            .ctx
            .input(|input| input.pointer.press_origin())
            .or(response.interact_pointer_pos());
        // Запоминаем начало рамки.
        if let Some(origin) = origin {
            // Первый угол рамки встаёт в точку нажатия.
            gesture::begin_marquee(state, origin.x, origin.y, additive);
        }
    }
    // Движение курсора растягивает рамку.
    if response.dragged() {
        // Второй угол рамки следует за курсором.
        if let Some(pointer) = response.interact_pointer_pos()
            && let Some(marquee) = state.timeline.marquee_mut()
        {
            // Обновляем положение второго угла.
            marquee.drag_to(pointer.x, pointer.y);
        }
        // Пока рамка тянется, выделение применяется каждый кадр.
        input.marquee_dragging = true;
    }
}

// Рисуем одну дорожку: заголовок слева и клипы в области времени.
fn show_track(
    // Контекст содержимого прокрутки.
    ui: &mut Ui,
    // Всё, что нужно клипам: геометрия, документ и раскладка строк.
    ctx: ClipsContext<'_>,
    // Состояние интерфейса: выделение, инструмент и активный жест.
    state: &mut UiState,
    // Дорожка, которую рисуем.
    track: &Track,
    // Вертикальные границы строки дорожки.
    span: Rangef,
    // Действия кадра.
    actions: &mut Vec<TimelineAction>,
    // Ввод, собранный при обходе дорожек.
    input: &mut TracksInput,
) {
    // Строка дорожки занимает всю ширину содержимого: заголовок и область времени делят её
    // по горизонтали. Место строки задаётся арифметикой раскладки, а не потоком раскладки egui:
    // иначе невидимые строки занимали бы место в кадре и сдвигали видимые.
    let row = Rect::from_x_y_ranges(ui.max_rect().x_range(), span);
    // Свой контекст отрисовки на строку. Идентификатор берётся от дорожки, а не от места
    // строки на экране: при прокрутке кнопки заголовка сохраняют фокус и своё состояние.
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .id(Id::new((TRACK_ROW_ID_SALT, track.id()))),
    );
    // Заголовок рисуется в колонке заголовков.
    let lane = ctx.frame.clips_at(row).shrink2(Vec2::new(0.0, LANE_GAP_PX));
    row_ui
        .painter()
        .rect_filled(lane, 0.0, ctx.config.theme.lane_bg);
    // Заголовок раскладывается по целой строке, а у края панели его обрезает прокрутка. Если сначала
    // обрезать место, кнопки сползут из ушедшей под край дорожки на соседнюю.
    let header = Rect::from_x_y_ranges(ctx.frame.header().x_range(), row.y_range());
    track_header::show(&mut row_ui, &ctx, state, track, header, actions);
    // Клипы дорожки рисуются в области времени по абсолютным координатам.
    clips::show_clips(
        &mut row_ui,
        ctx,
        state,
        track,
        row,
        actions,
        &mut input.marquee_hits,
    );
    transitions::show(&mut row_ui, ctx, state, track, row, actions);
}

// Рисуем линию плейхеда и его ручку.
//
// Плейхед рисуется последним, поверх линейки и дорожек: он не часть документа и не должен
// прятаться за делениями линейки. Поэтому вызов живёт у панели, а не внутри дорожек.
pub fn draw_playhead(
    ui: &Ui,
    frame: TimelineFrame,
    view: TimelineView,
    playhead: Time,
    theme: &AppTheme,
) {
    // Горизонтальная координата плейхеда считается общим окном времени.
    let x = frame.screen_x(view, playhead);
    // Плейхед за пределами видимой части не рисуется: он вне области времени.
    if x < frame.clips().min.x || x > frame.clips().max.x {
        return;
    }
    // Вертикальный отрезок плейхеда идёт от верха линейки до низа дорожек.
    let span = frame.playhead_span();
    // Живописец панели: линия проходит через линейку и дорожки.
    let painter = ui.painter();
    painter.line_segment(
        [Pos2::new(x, span.min), Pos2::new(x, span.max)],
        egui::Stroke::new(1.5, theme.accent),
    );
    // Ручка плейхеда — треугольник у линейки: за неё плейхед тянут по линейке.
    // Рукоятка — плашка с остриём: точка острия и есть текущий кадр.
    let (half, shoulder, tip) = (5.5, 9.0, 14.0);
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(x - half, span.min),
            Pos2::new(x + half, span.min),
            Pos2::new(x + half, span.min + shoulder),
            Pos2::new(x, span.min + tip),
            Pos2::new(x - half, span.min + shoulder),
        ],
        theme.accent,
        egui::Stroke::NONE,
    ));
}
