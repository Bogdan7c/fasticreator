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

// Импортируем прямоугольник, границы, живописец и отклик: плашка рисуется по готовому месту.
use eframe::egui::{Color32, Painter, Pos2, Rangef, Rect, Response, Sense, Stroke, Ui};
// Импортируем вид курсора: за край плашки тянут обрезку, за тело — перемещение.
use eframe::egui::CursorIcon;

// Импортируем конфиг: высоты дорожек, цвета и подписи берутся из него.
use crate::config::AppConfig;
// Импортируем действия интерфейса: панель возвращает их владельцу документа.
use crate::editor::EditorAction;
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::ClipId;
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
// Импортируем машину жеста: она решает, что отправить документу.
use crate::ui::timeline::gesture::{self, DragEnd, DragStep, EditModes};
// Импортируем раскладку дорожек: предпросмотр встаёт по строкам дорожек.
use crate::ui::timeline::rows::TrackRows;
// Импортируем доступность контрола и его признаки.
use crate::widgets::clip::{ClipChipParams, announce_clip_chip, clip_chip, clip_chip_state};
// Импортируем отметку выбора: она приходит от модели состояния интерфейса.
use crate::widgets::control::Selection;
// Импортируем подписи доступности и инструмент таймлайна.
use crate::state::timeline::TimelineTool;
// Импортируем шаги плана правки и правку связанной пары: без них не собрать разрез пары.
use crate::model::project::{EditPlan, LinkedEdit};
// Импортируем перевод шагов плана в команды документа.
use crate::ui::timeline::gesture::actions_for_steps;

// Отступ плашки клипа от кромок дорожки сверху и снизу.
const CLIP_VERTICAL_INSET_PX: f32 = 4.0;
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
#[derive(Debug, Clone, Copy)]
pub struct ClipsContext<'a> {
    // Области кадра: колонка заголовков, область времени, линейка и дорожки.
    pub frame: TimelineFrame,
    // Видимое окно времени: единственный перевод время→пиксели.
    pub view: TimelineView,
    // Вертикальная раскладка дорожек: по ней предпросмотр встаёт на нужную строку.
    pub rows: TrackRows<'a>,
    // Соотношение сторон кадра проекта для кадров плёнки.
    pub frame_aspect: f32,
    // Конфиг с высотами дорожек, цветами клипов и размерами заголовка.
    pub config: &'a AppConfig,
    // Документ проекта: только чтение.
    pub document: &'a Project,
    // Режимы монтажа кадра: прилипание, магнит и связь клипов.
    pub modes: EditModes,
}

// Итог сборки правки клипа вместе с его связанной парой.
struct LinkedOutcome {
    // Команды, которые уйдут владельцу документа: пусто, если правка отклонена.
    actions: Vec<EditorAction>,
    // Причина отказа модели: её объясняют словами.
    refusal: Option<crate::model::project::ClipOpError>,
    // Правка отклонена из-за места, а не из-за модели: слова для такого случая свои.
    blocked: bool,
}

// Собираем команды правки клипа вместе с участниками его связи.
//
// Правка самого клипа всегда идёт первой: паре нужно то же место, что и ему. Разрез и удаление
// пары — несколько команд, поэтому они уходят одной группой: документ применяет её целиком.
fn linked_edit(
    // Документ: по нему считаются последствия правки для пары.
    document: &Project,
    // Одна правка клипа, у которой есть последствия для пары.
    edit: LinkedEdit,
) -> LinkedOutcome {
    // Сама правка клипа под курсором.
    let own = own_step(edit);
    // Считаем последствия правки для участников связи.
    match document.plan_partner_edits(edit) {
        // Шаги участников посчитаны: собираем общий план одного действия.
        EditPlan::Steps(partner_steps) => {
            // Готовим список шагов под правку клипа и участников.
            let mut steps = Vec::with_capacity(partner_steps.len() + 1);
            // Правка клипа под курсором идёт первой.
            steps.push(own);
            // Дальше идут шаги участников связи в порядке дорожек.
            steps.extend(partner_steps);
            // Отдаём команды документа: вся правка пары — одна групповая команда,
            // поэтому в истории останется одна запись.
            LinkedOutcome {
                // Группа команд собирается из шагов плана одним переводом.
                actions: vec![EditorAction::Command(
                    crate::ui::timeline::gesture::group_command_for_steps(&steps),
                )],
                // Объяснять нечего: правка прошла.
                refusal: None,
                // Правка не отклонена.
                blocked: false,
            }
        }
        // Участнику связи мешает сосед: правка отклоняется целиком.
        EditPlan::Blocked { .. } => LinkedOutcome {
            // Команд не будет.
            actions: Vec::new(),
            // Причина — место, а не модель.
            refusal: None,
            // Пользователю скажем словами про конфликт.
            blocked: true,
        },
        // Участник связи не может поехать: причина та же, что у команды.
        EditPlan::Refused(error) => LinkedOutcome {
            // Команд не будет.
            actions: Vec::new(),
            // Причину объяснят словами.
            refusal: Some(error),
            // Правка не отклонена по месту.
            blocked: false,
        },
    }
}

// Переводим правку клипа в шаг плана: правка сама всегда выполняется первой.
fn own_step(edit: LinkedEdit) -> crate::model::project::EditStep {
    // Разбираем вид правки: у каждого свой шаг плана.
    match edit {
        // Обрезка края клипа.
        LinkedEdit::Trim { clip, edge, at } => crate::model::project::EditStep::Trim {
            // Клип, у которого двигают край.
            clip,
            // Край тот, за который потянули.
            edge,
            // Позиция края на таймлайне.
            at,
        },
        // Разрез клипа.
        LinkedEdit::Split { clip, at } => crate::model::project::EditStep::Split {
            // Клип, который режут.
            clip,
            // Точка разреза на таймлайне.
            at,
        },
        // Удаление клипа.
        LinkedEdit::Delete { clip } => crate::model::project::EditStep::Delete {
            // Клип, который удаляют.
            clip,
        },
    }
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
    actions: &mut Vec<EditorAction>,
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
    // Идентификатор клипа, за который тянет пользователь: он ведёт жест, даже уехав из вида.
    let dragged = state.timeline.drag().map(|drag| drag.primary());
    // Рисуем и обслуживаем каждую плашку.
    for (index, clip) in clips.iter().enumerate() {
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
        // Отклик клипа: клик, перетаскивание, наведение и фокус приходят от egui.
        let response = ui.interact(
            Rect::from_x_y_ranges(hit, Rangef::new(top, bottom)),
            ui.make_persistent_id(("timeline_clip", clip.id())),
            // Клик и перетаскивание сразу: порог отличает перетаскивание от клика по движению.
            Sense::click_and_drag(),
        );
        // Отметка выбора приходит от модели состояния интерфейса.
        let selection = Selection::of(state.is_clip_selected(clip.id()));
        // Рисуем плашку в её настоящих координатах.
        clip_chip(
            &painter,
            rect,
            ClipChipParams {
                // Данные клипа для имени и длительности.
                clip,
                // Тип дорожки выбирает начинку плашки.
                kind: track.kind(),
                // Заливка зависит от типа дорожки.
                fill: clip_color(track.kind(), ctx.config),
                // Сдвиг силуэтов кадров идёт от идентификатора, а не от позиции в списке.
                offset: clip.id().value() as usize,
                // Кадры плёнки повторяют соотношение сторон кадра проекта.
                frame_aspect: ctx.frame_aspect,
                // Конфиг для рамки и кольца фокуса.
                config: ctx.config,
            },
            // Признаки плашки собираются из отклика и отметки выбора.
            clip_chip_state(&response, selection),
        );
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
            if gesture::begin_move(
                state,
                ctx.view,
                ctx.document,
                clip.id(),
                grab,
                pointer_time,
                ctx.modes,
            ) {
                // Открываем транзакцию: все команды жеста войдут в одну запись истории.
                actions.push(EditorAction::BeginGesture);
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
            let target_track = ctx.rows.index_at(pointer.y);
            // Считаем предпросмотр и решаем, что отправить документу.
            match gesture::advance(
                state,
                ctx.document,
                ctx.view,
                pointer_time,
                target_track,
                ctx.modes,
            ) {
                // Движение изменило положение: документ получает команды жеста.
                DragStep::Commands(commands) => actions.extend(commands),
                // Место занято: команд нет, плашка покажет конфликт.
                DragStep::Blocked | DragStep::Idle => {}
            }
        }
        // Отпускание заканчивает жест: одну запись истории даёт подтверждение.
        if response.drag_stopped() {
            // Решение о завершении зависит от того, дошла ли правка до документа.
            let end = match state.timeline.drag().map(|drag| drag.is_placeable()) {
                // Правка дошла до документа или завершится созданием дорожки: подтверждаем.
                Some(true) => DragEnd::Commit,
                // Правка не дошла: документ не менялся, подтверждать нечего.
                Some(false) => DragEnd::Cancel,
                // Жест уже закрыт снаружи.
                None => DragEnd::Cancel,
            };
            // Применяем решение и объясняем причину отказа, если она есть.
            let finished = gesture::finish(state, end);
            // Действия жеста уходят владельцу документа.
            actions.extend(finished.actions);
            // Причина отказа модели объясняется словами: молчание здесь было бы потерей ввода.
            if let Some(error) = finished.refusal {
                // Текст причины сочиняет слой надписей, а не панель.
                state.notify(crate::ui::notices::command_error_text(
                    &crate::editor::CommandError::Clip(error),
                ));
            }
        }
        // Обычный клик меняет выделение; разрез инструментом остаётся на месте.
        handle_clip_click(&ctx, state, actions, clip, &response);
    }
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
                let fill = clip_color(
                    ctx.rows
                        .kind(track_index_of(ctx.document, placement.track))
                        .unwrap_or(
                            // Вид дорожки неизвестен: берём нейтральный вид по материалу клипа.
                            TrackKind::Video,
                        ),
                    ctx.config,
                );
                // Рисуем тень перемещения.
                draw_ghost(painter, rect, fill, drag.conflict(), ctx.config);
            }
        }
        // Обрезка: направляющая показывает новое положение края.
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
                None => ctx.config.theme.accent_teal,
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
        config.theme.accent_teal.gamma_multiply(MARQUEE_FILL_ALPHA),
    );
    // Границы рамки заметны и на тёмном фоне, и поверх плашек.
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(MARQUEE_STROKE_WIDTH, config.theme.accent_teal),
        eframe::egui::StrokeKind::Inside,
    );
}

// Обрабатываем клик по клипу: выделение или разрез в позиции плейхеда.
fn handle_clip_click(
    // Всё, что нужно клипам: документ и режим связи.
    ctx: &ClipsContext<'_>,
    // Состояние интерфейса: выделение и инструмент.
    state: &mut UiState,
    // Действия кадра.
    actions: &mut Vec<EditorAction>,
    // Клип, по которому кликнули.
    clip: &Clip,
    // Отклик плашки.
    response: &Response,
) {
    // Объявляем плашку программе чтения с экрана и вешаем подсказку с границами клипа.
    // Подпись нужна всегда: она объясняет и выбранность, и границы материала.
    let selection = Selection::of(state.is_clip_selected(clip.id()));
    announce_clip_chip(response, clip, selection);
    // Дальше нас интересует только настоящий клик.
    if !response.clicked() {
        return;
    }
    // Инструмент разреза срабатывает по конкретному клипу в позиции плейхеда.
    if state.timeline.tool == TimelineTool::Split {
        // При включённой связи пара видео и звука режется вместе с этим клипом.
        let linked = ctx.modes.linked;
        // Считаем разрез вместе с участниками связи: команда одна, поэтому история получит одну запись.
        let edit = LinkedEdit::Split {
            // Клип, по которому кликнули.
            clip: clip.id(),
            // Точка разреза — позиция плейхеда.
            at: state.player.playhead,
        };
        // Без связи документ режет один клип: путь тот же, меняется только состав шагов.
        let outcome = if linked && ctx.document.has_link(clip.id()) {
            // Связанная пара: считаем последствия для участников.
            linked_edit(ctx.document, edit)
        } else {
            // Одиночный клип: шаг плана один.
            LinkedOutcome {
                // Разрез одного клипа обычной командой.
                actions: actions_for_steps(&[own_step(edit)]),
                // Объяснять нечего.
                refusal: None,
                // Правка не отклонена.
                blocked: false,
            }
        };
        // Объясняем отказ словами, если пара не может разрезаться.
        match (outcome.refusal, outcome.blocked) {
            // Причина модели называет себя сама.
            (Some(error), _) => state.notify(crate::ui::notices::command_error_text(
                &crate::editor::CommandError::Clip(error),
            )),
            // Место участника пары занято: объясняем конфликтом.
            (None, true) => state.notify(crate::ui::notices::LINKED_EDIT_BLOCKED),
            // Правка прошла: объяснять нечего.
            (None, false) => {}
        }
        // Команды разреза уходят владельцу документа.
        actions.extend(outcome.actions);
        // После команды возвращаем безопасный инструмент выбора.
        state.timeline.select_tool(TimelineTool::Select);
        return;
    }
    // Модификаторы клавиатуры включают режим добавления к выделению.
    let additive = response.ctx.input(|input| {
        // Shift добавляет диапазон, Ctrl или Command — отдельный клип.
        input.modifiers.shift || input.modifiers.command || input.modifiers.ctrl
    });
    // Клик с модификатором дополняет выделение: при включённой связи — вместе с парой клипа.
    if additive {
        // Связь расширяет набор: пара выделяется целиком.
        if ctx.modes.linked && ctx.document.has_link(clip.id()) {
            // Собираем выделение группы вместе с клипом под курсором.
            let mut clips = ctx.document.linked_partners(clip.id());
            // Клип под курсором встаёт последним: он становится главным.
            clips.push(clip.id());
            // Дополняем прежнее выделение группой.
            state.set_selection(&clips, true);
            // Выделение группы уже применено.
            return;
        }
        // Повторный клик по выделенному клипу снимает выделение.
        state.toggle_clip_selection(clip.id());
        return;
    }
    // Обычный клик выделяет клип: при включённой связи — вместе с его парой.
    let linked = ctx.modes.linked;
    // Связь расширяет выделение всей группой клипа.
    gesture::select_with_links(state, ctx.document, clip.id(), linked);
}

// Считаем координаты плашки клипа в экранных координатах.
pub fn visual_range(
    // Области кадра: область времени панели.
    frame: TimelineFrame,
    // Видимое окно времени.
    view: TimelineView,
    // Клип, чьи координаты нужны.
    clip: &Clip,
    // Область клипов дорожки.
    area: Rect,
) -> Rangef {
    // Начало и конец клипа переводятся в координаты одним и тем же окном времени.
    let start = frame.screen_x(view, clip.start());
    let end = frame.screen_x(view, clip.end());
    // Плашка не бывает нулевой ширины: клип нулевой длительности в документе не существует,
    // но при очень мелком масштабе округление могло бы дать точку — оставляем минимальный штрих.
    let end = if end <= start { start + 1.0 } else { end };
    // Далеко уехавшие плашки не нужно тянуть через весь экран: обрезаем по видимой области.
    Rangef::new(start.max(area.min.x - 1.0), end.min(area.max.x + 1.0))
}

// Считаем свободное место слева от плашки: до соседа или до края области времени.
//
// Сосед берётся прямо из списка клипов дорожки: клипы идут по времени, поэтому предыдущий
// в списке и есть левый сосед. Промежуточный набор координат для этого не нужен.
fn free_space_before(
    // Номер клипа в списке дорожки.
    index: usize,
    // Клипы дорожки в порядке времени.
    clips: &[Clip],
    // Области кадра.
    frame: TimelineFrame,
    // Видимое окно времени.
    view: TimelineView,
    // Область клипов дорожки.
    area: Rect,
) -> f32 {
    // Координата левого края плашки.
    let left = visual_range(frame, view, &clips[index], area).min;
    // Левый сосед: у первого клипа его нет, поэтому ограничением служит край области времени.
    let limit = match index.checked_sub(1).and_then(|prev| clips.get(prev)) {
        // Сосед есть: расширяться можно до его правого края.
        Some(previous) => visual_range(frame, view, previous, area).max,
        // Соседа нет: расширяться можно до левого края области времени.
        None => area.min.x,
    };
    // Свободное место не бывает отрицательным: перекрытие клипов расширения не даёт.
    (left - limit).max(0.0)
}

// Считаем свободное место справа от плашки: до соседа или до края области времени.
fn free_space_after(
    // Номер клипа в списке дорожки.
    index: usize,
    // Клипы дорожки в порядке времени.
    clips: &[Clip],
    // Области кадра.
    frame: TimelineFrame,
    // Видимое окно времени.
    view: TimelineView,
    // Область клипов дорожки.
    area: Rect,
) -> f32 {
    // Координата правого края плашки.
    let right = visual_range(frame, view, &clips[index], area).max;
    // Правый сосед: у последнего клипа его нет, поэтому ограничением служит край области времени.
    let limit = match clips.get(index + 1) {
        // Сосед есть: расширяться можно до его левого края.
        Some(next) => visual_range(frame, view, next, area).min,
        // Соседа нет: расширяться можно до правого края области времени.
        None => area.max.x,
    };
    // Свободное место не бывает отрицательным: перекрытие клипов расширения не даёт.
    (limit - right).max(0.0)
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
    let shadow = rect.translate(eframe::egui::vec2(0.0, DRAG_SHADOW_OFFSET_PX));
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
        eframe::egui::StrokeKind::Inside,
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
pub fn clip_color(kind: TrackKind, config: &AppConfig) -> Color32 {
    // Каждому типу дорожки соответствует свой цвет клипа.
    match kind {
        TrackKind::Video => config.theme.clip_video,
        TrackKind::Text => config.theme.clip_text,
        TrackKind::Audio => config.theme.clip_audio,
    }
}
