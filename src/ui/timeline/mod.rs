//! Нижний таймлайн: тулбар, линейка, дорожки и полоса прокрутки.
//!
//! Панель не считает геометрию времени сама: её считает `timeline::view` из начала видимого
//! диапазона и масштаба, а панель только переводит время в экранные координаты одним вызовом
//! и рисует фигуры. Клипы размещаются по времени абсолютно, а не цепочкой элементов раскладки.
//!
//! Панель не меняет документ: она читает его и возвращает типизированные действия.
//! Масштаб, видимое окно и выделение живут в `state::timeline` и `state::UiState`.

// Тулбар с инструментами, зумом и режимами.
pub(crate) mod toolbar;
// Линейка времени: деления, подписи, маркеры проекта и скраббинг.
mod ruler;
// Дорожки: прокрутка, заголовки дорожек и линия плейхеда.
mod track_header;
mod tracks;
// Переходы на склейках.
/// Лезвие: разрез в точке нажатия.
mod blade;
/// Меню клипа и пустого места дорожки.
mod clip_menu;
mod fine_trim;
mod former_marks;
mod transitions;
// Клипы дорожки: отрисовка плашек, выбор, перемещение, обрезка и предпросмотр жеста.
mod clips;
mod compound_body;
mod end_marks;
mod graphic_ends;
// Видимая часть дорожки: какие клипы попадают в кадр и где стоят их плашки.
mod visible;
// Машина жеста: что отправить документу и когда жест заканчивается.
pub(crate) mod gesture;
pub use gesture::{ClipChoice, choose_clip};
// Разбор нажатия по плашке: за что именно взялся пользователь.
mod grab;
mod groups;
#[cfg(test)]
pub use groups::rows_shown;
// Вертикальная раскладка дорожек: где стоит строка и что под курсором.
mod range_band;
mod ready_strip;
mod rows;
// Полоса горизонтальной прокрутки.
mod scrollbar;
// Маленькое поле имени маркера: переименование и удаление у его линии.
mod marker_editor;
mod path_bar;
pub(in crate::ui) mod pointing_marks;
// Приём переноса материала из библиотеки: предпросмотр и команда вставки.
mod drop_creative;
mod effect_layer;
pub use effect_layer::layer_range;
mod balance_button;
mod drop_media;
mod fade_handles;
mod fall_marks;
mod mixer;
mod object_lanes;
mod repair_bar;
mod speed_line;
mod track_effects;
mod track_role;
mod track_sound;
mod variant_marks;
mod voice_take;
mod volume_line;
// Раскрываемые keyframe-lanes и их pointer-ввод.
mod keyframes;
/// Ноты выбранного инструмента.
mod notes;
mod notes_on_clip;
// Тесты геометрии панели: настоящий кадр таймлайна без окна.
#[cfg(test)]
mod tests;

// Реэкспорт доступности кнопок истории: её считает владелец документа.
pub use clip_body::ClipVisuals;
pub use toolbar::HistoryButtons;
// Начинка клипов: полоска кадров и форма волны.
mod clip_body;

// Намерение, которое панель таймлайна отдаёт слою приложения.
//
// Документ, transport и настройки рабочего пространства принадлежат разным владельцам,
// поэтому панель называет область ответственности, а не меняет её напрямую.
#[derive(Debug, Clone, PartialEq)]
pub enum TimelineAction {
    // Намерение над документом: команда монтажа или управление историей и жестом.
    Document(EditorAction),
    /// Запрос монтажа, общий с клавиатурой: его исполняет приложение.
    Editor(EditorActionRequest),
    /// Плитка библиотеки, отпущенная на дорожках.
    Creative(CreativeDrop),
    // Намерение над единым PlayerState и media transport.
    Transport(TransportAction),
    // Намерение над настройками рабочего пространства: их владелец — не документ.
    Workspace(WorkspaceAction),
    /// Сбалансировать звук под эту громкость.
    BalanceSound(LoudnessTarget),
    StopBalancingSound,
    /// Войти в составной клип, который стоит на дорожке.
    OpenCompoundClip(ClipId),
    /// Перейти в монтаж, названный в пути.
    OpenSequence(SequenceId),
    /// Просьба к слежению за предметами.
    Track(TrackRequest),
}

// Реализация перевода действий в намерения панели.
impl From<EditorAction> for TimelineAction {
    // Действие документа становится намерением над документом.
    fn from(action: EditorAction) -> Self {
        // Разбирать вид действия не нужно: он сохраняется как есть.
        Self::Document(action)
    }
}

// Ширина полосы у края вида, в которой таймлайн сам прокручивается за курсором.
//
// Порог задан в экранных точках и не зависит от масштаба времени: он про руку пользователя.
const AUTOSCROLL_MARGIN_PX: f32 = 24.0;
/// Сколько рука должна пройти к краю, чтобы автопрокрутка включилась.
const AUTOSCROLL_TRAVEL_PX: f32 = 8.0;
// Наибольший шаг автопрокрутки за кадр у самой кромки вида.
const AUTOSCROLL_MAX_STEP_PX: f32 = 14.0;

// Открыт ли жест владельца документа.
//
// Панель обязана это знать: она открывает свою транзакцию тем же вызовом, и если владелец
// документа закрыл жест сам (Escape, смена проекта), продолжать жест таймлайна нельзя —
// иначе следующие команды попали бы в уже закрытую транзакцию и стали бы отдельными записями.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentGesture {
    // Жеста нет: команда монтажа станет отдельной записью истории.
    Idle,
    // Жест открыт: все команды входят в него.
    Open,
}

// Реализация чтения признака: панель сверяет с ним свой жест.
impl DocumentGesture {
    // Проверяем, открыт ли жест.
    pub fn is_open(self) -> bool {
        // Разбираем оба состояния честно, без сравнения значений перечисления в коде панели.
        match self {
            // Жест открыт.
            Self::Open => true,
            // Жеста нет.
            Self::Idle => false,
        }
    }
}

use crate::model::knowledge::KnownProject;
use crate::ui::inspector::subjects_of;
use crate::widgets::deed::{self, Onward};
use egui::{Rect, Ui, Vec2};
use std::iter;

use crate::config::AppConfig;
use crate::editor::EditorAction;
use crate::model::ids::ClipId;
use crate::model::project::{FineTrimKind, Project, SequenceId};
use crate::model::sound_care::LoudnessTarget;
use crate::model::time::{Time, TimeSpan};
use crate::state::UiState;
use crate::state::drag::DragKind;
use crate::state::player::TransportAction;
use crate::state::sequence::SequenceTrail;
use crate::timeline::layout::{
    PanelHeights, PanelSections, TRACK_GUTTER_PX, TimelineFrame, TimelineLayout,
};
use crate::ui::editor_request::EditorActionRequest;
use crate::ui::inspector::TrackRequest;
use crate::workspace::{OccupiedSettings, WorkspaceAction};
pub use drop_creative::CreativeDrop;

/// О ком кнопки панели: выделенное, а когда не выделено ничего — то, что под курсором времени.
pub(in crate::ui) fn chosen_or_shown(state: &UiState) -> impl Iterator<Item = String> {
    let names = move || {
        let chosen = subjects_of(state);
        match chosen.is_empty() {
            true => vec![deed::UNDER_PLAYHEAD.to_owned()],
            false => chosen.iter().map(ToString::to_string).collect(),
        }
    };
    iter::once_with(names).flatten()
}

// Рисуем нижнюю зону таймлайна и собираем действия, которые запросил пользователь.
pub fn show(
    // Контекст нижней панели.
    ui: &mut Ui,
    // Состояние зума, плейхеда и выделения.
    state: &mut UiState,
    // Конфиг с высотами дорожек и цветами клипов.
    config: &AppConfig,
    // Документ проекта вместе с посчитанным о нём: только чтение.
    document: &KnownProject<'_>,
    // Что панели сообщает приложение.
    inputs: TimelineInputs<'_>,
) -> Vec<TimelineAction> {
    let TimelineInputs {
        history,
        document_gesture,
        before_drag,
        trail,
        options,
        visuals,
    } = inputs;
    // Действия кадра: панель собирает их, а применяет слой приложения.
    let mut actions: Vec<TimelineAction> = Vec::new();
    state.see_tracks();
    if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|input| input.pointer.any_pressed()) {
        state.title_tool.finish_writing();
    }
    // Жест документа закрылся без участия панели: свои стартовые значения нужно забыть.
    if state.timeline.drag().is_some() && !document_gesture.is_open() {
        // Документ уже вернулся к состоянию до жеста: панель просто отпускает жест.
        state.timeline.end_drag();
    }
    // Keyframe drag открывает тот же document gesture, но хранит свой адрес отдельно от clip drag.
    // Если gesture закрыли Escape, сменой проекта или потерей фокуса, stale ключ нельзя оставлять.
    if state.timeline.keys.drag().is_some() && !document_gesture.is_open() {
        state.timeline.keys.cancel_drag();
    }
    if state.timeline.notes.hand.is_some() && !document_gesture.is_open() {
        state.timeline.notes.hand = None;
    }
    if state.timeline.speed_line.drag().is_some() && !document_gesture.is_open() {
        state.timeline.speed_line.release();
    }
    if state.timeline.sound_hand.is_busy() && !document_gesture.is_open() {
        state.timeline.sound_hand.release();
    }
    if !ui.input(|input| input.pointer.any_down() || input.pointer.any_released()) {
        state.timeline.sound_hand.forget_undecided();
    }
    // Перетаскивание маркера живёт той же транзакцией: закрытый жест снимает и его.
    if state.marker.is_dragging() && !document_gesture.is_open() {
        // Маркер уже вернулся на прежнее место: панель просто отпускает жест.
        state.marker.end_drag();
        // Направляющая линия прилипания прежнего жеста больше не нужна.
        state.timeline.clear_snap_guide();
    }
    // Постоянная геометрия панели берётся из конфига.
    let layout = TimelineLayout::from_config(config);
    // Делим отведённое панели место: тулбар, тело, полоса прокрутки.
    let whole = ui.max_rect();
    // Микшер стоит справа от дорожек, а тулбар над ними идёт во всю ширину.
    let mut panel = whole;
    if options.mixer_visible {
        panel.max.x -= mixer::width(document, whole.width());
    }
    // Полоса появления и ухода продолжает строку пути: вместе они и занимают место над линейкой.
    let ends_height = graphic_ends::height(document);
    let sections = PanelSections::split(
        panel,
        layout,
        PanelHeights {
            toolbar: config.layout.timeline_toolbar_height,
            path: path_bar::height(trail) + ends_height,
            keyframes: keyframes::area_height(state, config),
            notes: notes::area_height(state, config, document),
        },
    );
    // Щелчок по дорожкам или линейке снимает выбор ключей и нот.
    if ui.rect_contains_pointer(sections.body) && ui.input(|input| input.pointer.any_pressed()) {
        state.leave_keys();
        state.leave_notes();
    }
    // Рабочий диапазон проекта нужен линейке, прокрутке, вписыванию и плейхеду.
    // Перетаскивание укорачивает проект, и вид, прижатый к его концу, уезжал бы под рукой.
    let project = TimeSpan::of_project(
        document
            .content_duration()
            .max(before_drag.content_duration()),
    );
    // Область дорожек занимает тело под линейкой.
    let tracks_area = Rect::from_min_max(
        egui::Pos2::new(
            sections.body.min.x,
            sections.body.min.y + layout.ruler_height,
        ),
        sections.body.max,
    );
    // Области кадра считаются один раз: из них живут линейка, дорожки и плейхед.
    let frame = TimelineFrame::new(layout, tracks_area);
    // Ширина области времени известна из раскладки: по ней считаются масштаб и границы прокрутки.
    let clips_width = frame.clips_width();
    state.timeline.remember_body_width(clips_width);
    // Режимы монтажа кадра: прилипание снимается модификатором Alt на время жеста.
    let modes = edit_modes(ui, state, inputs.options.occupied);
    // Тулбар: инструменты, зум и режимы. Кнопки правок берут выделенное, а без него — то, что под курсором времени.
    let onward = Onward::from_here(ui);
    actions.extend(toolbar::show(
        // Место отрисовки: полоса тулбара с отступом в один пиксель под разделитель.
        ui,
        // Размер строки: ширина панели и высота тулбара из конфига.
        Vec2::new(whole.width(), sections.toolbar.height()),
        state,
        // Данные кадра для тулбара: рабочий диапазон, плейхед, ширина области времени.
        toolbar::ToolbarFrame {
            project,
            playhead: state.player.playhead(),
            clips_width,
            history,
            // Пауза при скраббинге: её включает переключатель режимов.
            pause_on_scrub: options.pause_on_scrub,
            mixer_visible: options.mixer_visible,
            balance: balance_button::availability(document),
        },
        config,
    ));
    onward.belongs_to(ui, chosen_or_shown(state));
    let (path_area, ends_area) = sections
        .path
        .split_top_bottom_at_y(sections.path.bottom() - ends_height);
    actions.extend(path_bar::show(ui, path_area, trail, document, config));
    // Колесо мыши над телом: горизонтальная прокрутка и зум вокруг курсора.
    handle_wheel(ui, state, (frame, sections.notes), project, clips_width);
    // Автопрокрутка: у краёв вида таймлайн сам везёт окно за курсором.
    follow_pointer_edges(ui, state, frame, project, clips_width);
    // При воспроизведении playhead остаётся в viewport, не меняя ручной зум или document.
    if state.player.is_playing() {
        // Граница состояния владеет началом окна и самостоятельно ограничивает его проектом.
        state
            .timeline
            .scroll_time_into_view(state.player.playhead(), project, clips_width);
    }
    // Пересобираем окно времени: ввод и follow-playhead могли изменить видимое начало.
    let view = state.timeline.view(project, clips_width);
    state.timeline.remember_view_start(view);
    // Видимый диапазон нужен линейке и полосе прокрутки: он считается от готового окна.
    let visible = view.visible_range(clips_width);
    graphic_ends::show(ui, ends_area, (frame, view), document, config, &mut actions);
    // Lanes занимают собственную полосу между toolbar и ruler: их ключи используют тот же
    // TimelineView, что clip boxes, marker и playhead, поэтому координаты не расходятся.
    let onward = Onward::from_here(ui);
    actions.extend(keyframes::show(
        ui,
        sections.keyframes,
        (frame, view),
        state,
        config,
        document,
    ));
    onward.belongs_to(ui, chosen_or_shown(state));
    // Прокручиваемые дорожки: заголовки, клипы, линия плейхеда и действия пользователя.
    actions.extend(tracks::show(
        ui,
        (frame, view),
        state,
        config,
        tracks::Documents {
            shown: document,
            before_drag,
        },
        modes,
        visuals,
    ));
    path_bar::paint_window(ui, frame, view, trail, document, config);
    // Линейка рисуется поверх дорожек: она закреплена по вертикали и не уезжает с прокруткой.
    // Она же обслуживает маркеры: попадание по маркеру забирает клик себе.
    if let Some(range) = state.timeline.range.within(document.content_duration()) {
        range_band::paint(ui, frame, view, range, config);
    }
    let ruler_outcome = ruler::show(ui, frame, view, document, state, modes, config);
    for (span, name) in state.pointing.spans() {
        pointing_marks::over_span(ui, (frame, view), span, name, config);
    }
    ready_strip::show(ui, frame, view, &state.ready_strip, config);
    // Намерения маркеров уходят тем же маршрутом, что и команды монтажа.
    actions.extend(ruler_outcome.actions);
    // Линейка не меняет плейхед: переводим фазы жеста в типизированные действия транспорта.
    actions.extend(ruler_outcome.scrub.into_iter().map(|phase| match phase {
        // Одиночный клик означает обычный seek с паузой.
        ruler::ScrubPhase::Seek(at) => TimelineAction::Transport(TransportAction::Seek(at)),
        // Начало drag передаёт настройку workspace о паузе скраббинга.
        ruler::ScrubPhase::Begin(at) => TimelineAction::Transport(TransportAction::BeginScrub {
            at,
            pause_playback: options.pause_on_scrub,
        }),
        // Промежуточная точка обновляет requested time.
        ruler::ScrubPhase::Update(at) => {
            TimelineAction::Transport(TransportAction::UpdateScrub(at))
        }
        // Последняя точка закрывает фазу скраббинга.
        ruler::ScrubPhase::End(at) => TimelineAction::Transport(TransportAction::EndScrub(at)),
    }));
    let onward = Onward::from_here(ui);
    notes::show(
        ui,
        sections.notes,
        (frame, view),
        state,
        config,
        document,
        &mut actions,
    );
    onward.belongs_to(ui, chosen_or_shown(state));
    // Полоса горизонтальной прокрутки: своё окно времени вместо встроенной прокрутки.
    scrollbar::show(
        ui,
        sections.scrollbar,
        frame.clips(),
        project,
        visible,
        &mut state.timeline,
        config,
    );
    // Подсказка не создаёт дорожку или hitbox: drop receiver и точное время остаются прежними.
    if document.tracks().is_empty() {
        fasticreator_ui::empty_hint::paint(
            ui.painter(),
            frame.clips(),
            fasticreator_ui::empty_hint::EmptyHint {
                label: crate::ui::notices::TIMELINE_EMPTY_HINT,
                color: config.theme.text_secondary,
                font: egui::FontId::proportional(config.widget_layout.empty_hint_font_size),
                icon_size: config.widget_layout.empty_hint_icon_size,
                gap: config.widget_layout.empty_hint_gap,
            },
        );
    }
    // Плейхед рисуется последним: он лежит поверх линейки, дорожек и полосы прокрутки.
    tracks::draw_playhead(ui, frame, view, state.player.playhead(), &config.theme);
    // Заголовок колонки линейки показывает время плейхеда: он рисуется поверх линейки.
    draw_playhead_time(
        ui,
        frame,
        state.player.playhead(),
        document.settings().frame_rate(),
        config,
    );
    if options.mixer_visible {
        let area = Rect::from_min_max(sections.toolbar.right_bottom(), whole.max);
        let documents = track_sound::SoundDocuments {
            shown: document,
            before_drag,
            visuals,
        };
        mixer::show(ui, area, state, config, documents, &mut actions);
    }
    // Внешние причины закончить жест: отпускание кнопки и потеря фокуса окна.
    let (pointer_down, window_focused) =
        ui.input(|input| (input.pointer.any_down(), input.focused));
    actions.extend(
        gesture::guard(state, pointer_down, window_focused)
            .into_iter()
            .map(TimelineAction::from),
    );
    // Возвращаем намерения кадра: их применяет слой приложения.
    actions
}

// Собираем режимы монтажа кадра: кнопки состояния и модификатор временного отключения.
//
// Alt снимает прилипание только на время удержания: так правку можно поставить точно мимо цели,
// не выключая режим кнопкой и не забывая включить его обратно.
fn edit_modes(
    // Место отрисовки: у него читаются модификаторы клавиатуры.
    ui: &Ui,
    // Состояние интерфейса: переключатели режимов таймлайна.
    state: &UiState,
    occupied: OccupiedSettings,
) -> gesture::EditModes {
    // Клип между соседями двигают с зажатым Alt: там он выбирает правку, а не снимает прилипание.
    let alt_selects_slide = state.timeline.drag().is_some_and(|drag| {
        matches!(drag.kind(), DragKind::Fine(trim) if matches!(trim.kind(), FineTrimKind::Slide { .. }))
    });
    // Модификатор временного отключения прилипания.
    let snap_disabled = !alt_selects_slide && ui.input(|input| input.modifiers.alt);
    // Собираем режимы: прилипание действует, если кнопка включена и модификатор не снял его.
    gesture::EditModes {
        // Кнопка прилипания и модификатор вместе решают, работает ли прилипание.
        snapping: state.timeline.snapping && !snap_disabled,
        // Магнит главной дорожки: кнопка режима.
        magnet: state.timeline.main_magnet,
        // Связь клипов: кнопка режима.
        linked: state.timeline.linked_tracks,
        // Порог прилипания в экранных точках берётся из конфига.
        snap_threshold_px: crate::config::LayoutConfig::TIMELINE_SNAP_THRESHOLD_PX,
        occupied: occupied.clip.spot(),
        press_px: occupied.press_within(),
    }
}

/// Состояние приложения, которое панель показывает, но не хранит.
pub struct TimelineInputs<'a> {
    /// Доступность кнопок истории правок.
    pub history: HistoryButtons,
    /// Открыт ли жест владельца документа: панель сверяет с ним свой жест.
    pub document_gesture: DocumentGesture,
    /// Документ без предпросмотра перетаскивания; вне жеста — тот же самый.
    pub before_drag: &'a Project,
    /// Дорога к открытому монтажу.
    pub trail: &'a SequenceTrail,
    /// Настройки рабочего пространства, которые панель показывает и меняет.
    pub options: TimelineOptions,
    /// Кадры и волны клипов.
    pub visuals: &'a dyn ClipVisuals,
}

// Настройки рабочего пространства, которые показывает и меняет панель таймлайна.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineOptions {
    // Ставить ли воспроизведение на паузу, когда пользователь тянет плейхед.
    pub pause_on_scrub: bool,
    /// Показан ли микшер.
    pub mixer_visible: bool,
    /// Что делать, когда клип ведут на занятое место.
    pub occupied: OccupiedSettings,
}

// Ведём окно времени за курсором у краёв вида: так клип можно утащить дальше одного экрана.
//
// Скорость растёт по мере приближения к краю, но ограничена сверху: иначе у самой кромки
// вид улетал бы рывками. Порог считается в экранных точках: он про руку, а не про время.
fn follow_pointer_edges(
    ui: &Ui,
    state: &mut UiState,
    frame: TimelineFrame,
    project: TimeSpan,
    clips_width: f32,
) {
    // Автопрокрутка нужна только во время жеста.
    if !state.timeline.is_interacting() {
        // В покое вид не двигается.
        return;
    }
    // Положение курсора: без него непонятно, у какого края он стоит.
    let hand = ui.input(|input| input.pointer.press_origin().zip(input.pointer.latest_pos()));
    let Some((pressed, pointer)) = hand else {
        // Курсор неизвестен или кнопка уже отпущена.
        return;
    };
    // Область времени задаёт границы автопрокрутки.
    let clips = frame.clips();
    let step = autoscroll_step(pressed.x, pointer.x, clips.x_range());
    // Нулевой шаг означает, что курсор не у края.
    if step == 0.0 {
        // Прокручивать нечего.
        return;
    }
    // Двигаем окно времени на посчитанный шаг: положительный сдвиг двигает время вперёд.
    state.timeline.scroll_by_pixels(step, project, clips_width);
    // Просим следующий кадр: без него автопрокрутка остановилась бы до следующего ввода.
    ui.ctx().request_repaint();
}

/// Шаг автопрокрутки: к началу — отрицательный, к концу — положительный, в середине ноль.
///
/// Клип могли взять у самого края. Пока рука не потянулась к этому краю, вид стоит: иначе
/// клип уезжал бы, хотя его просто держат.
fn autoscroll_step(pressed: f32, pointer: f32, shown: egui::Rangef) -> f32 {
    let toward = |travel: f32, room: f32, distance: f32| {
        let enough = AUTOSCROLL_TRAVEL_PX.min(room.max(0.0) / 2.0);
        if distance < AUTOSCROLL_MARGIN_PX && travel > enough {
            autoscroll_speed(distance)
        } else {
            0.0
        }
    };
    let to_end = toward(pointer - pressed, shown.max - pressed, shown.max - pointer);
    let to_start = toward(pressed - pointer, pressed - shown.min, pointer - shown.min);
    to_end - to_start
}

// Считаем шаг автопрокрутки по расстоянию до края вида.
fn autoscroll_speed(distance_to_edge: f32) -> f32 {
    // Расстояние до края может быть отрицательным, если курсор вышел за область.
    let distance = distance_to_edge.max(0.0);
    // Доля от порога задаёт скорость: у самой кромки она максимальная.
    let ratio = 1.0 - (distance / AUTOSCROLL_MARGIN_PX).min(1.0);
    // Шаг ограничен сверху: рывков у кромки не будет.
    ratio * AUTOSCROLL_MAX_STEP_PX
}

// Обрабатываем колесо мыши над телом таймлайна: горизонтальная прокрутка и зум.
fn handle_wheel(
    ui: &Ui,
    state: &mut UiState,
    (frame, notes): (TimelineFrame, Rect),
    project: TimeSpan,
    clips_width: f32,
) {
    // Колесо относится к таймлайну, только если курсор стоит над его телом.
    let Some(pointer) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    // Область тела: линейка и дорожки вместе.
    let body = frame.ruler().union(frame.tracks());
    // Сетка нот стоит в том же времени, и колесо над ней ведёт его так же.
    if !body.contains(pointer) && !notes.contains(pointer) {
        return;
    }
    // Управление масштабом идёт модификатором: без него колесо прокручивает дорожки по вертикали.
    let (zoom_delta, scroll_delta) = ui.input(|input| {
        // Значение приближения собирается egui из колеса с модификатором масштаба.
        (input.zoom_delta(), input.smooth_scroll_delta())
    });
    // Приближение вокруг курсора: время под ним остаётся на месте.
    if zoom_delta != 1.0 {
        // Якорь — курсор внутри области времени.
        let anchor = (pointer.x - frame.clips().min.x).clamp(0.0, clips_width);
        state
            .timeline
            .zoom_around(zoom_delta, anchor, project, clips_width);
        return;
    }
    // Горизонтальная прокрутка приходит от горизонтального колеса или от Shift с колесом.
    if scroll_delta.x != 0.0 {
        // Положительная дельта означает сдвиг содержимого вправо, то есть вид назад во времени.
        state
            .timeline
            .scroll_by_pixels(-scroll_delta.x, project, clips_width);
    }
}

// Рисуем время плейхеда в колонке заголовков линейки.
fn draw_playhead_time(
    ui: &Ui,
    frame: TimelineFrame,
    playhead: Time,
    frame_rate: crate::model::settings::FrameRate,
    config: &AppConfig,
) {
    // Колонка заголовков линейки идёт от левого края дорожек до начала области времени.
    let header = Rect::from_min_max(
        frame.ruler().min,
        egui::Pos2::new(
            (frame.ruler().min.x + frame.header().width() + TRACK_GUTTER_PX)
                .min(frame.ruler().max.x),
            frame.ruler().max.y,
        ),
    );
    // Подпись рисуется только там, где для неё есть место.
    if header.width() < 20.0 {
        return;
    }
    // Живописец колонки: подпись не залезает в область времени.
    let painter = ui.painter_at(header);
    painter.text(
        // Подпись стоит по центру колонки.
        header.center(),
        // Якорь подписи по центру.
        egui::Align2::CENTER_CENTER,
        // Время плейхеда с кадрами: по нему видно, где стоит монтажный курсор.
        // У проекта короче часа часы не показываются: колонка заголовков узкая.
        crate::state::format_timecode_frames(playhead, frame_rate),
        // Шрифт подписи линейки.
        crate::theme::fonts::digits(11.0),
        // Цвет основного текста панели.
        config.theme.text_primary,
    );
}
