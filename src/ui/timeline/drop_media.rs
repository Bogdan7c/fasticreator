//! Приём переноса материала из библиотеки на таймлайн.
//!
//! Пока карточку тянут, панель показывает **предпросмотр**: куда встанет клип, на какую дорожку
//! и с каким временем. Предпросмотр считается тем же `Project::plan_insert`, которым проверяет
//! себя команда вставки: поэтому зелёная плашка не может пообещать то, что команда потом
//! отклонит.
//!
//! Клип создаётся **командой** владельца документа: перенос не пишет в документ сам.
//! Материал берётся из источника по `MediaId`: перетаскивание не приносит в монтаж данные,
//! которых в проекте нет, а повторное использование источника даёт новый `ClipId`.
//!
//! Куда встаёт клип:
//! - на дорожку под курсором, если она принимает материал и место свободно;
//! - на **новую** дорожку, если дорожки под курсором нет (пустой проект или место ниже
//!   последней дорожки) — тогда дорожка и клип появляются одной правкой и отменяются вместе;
//! - никуда, если дорожка не принимает материал: панель показывает причину, а не делает вид,
//!   что перенос возможен.

// Импортируем геометрию, живописца и отклик приёмника.
use crate::config::AppTheme;
use egui::{FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

// Импортируем переносимый материал библиотеки.
use crate::library::DraggedMaterial;
// Импортируем команду монтажа и действие интерфейса.
use super::TimelineAction;
use crate::editor::{EditorAction, EditorCommand};
// Импортируем типы документа: описание клипа, скорость, проект и вид дорожки.
use crate::model::ids::TrackId;
use crate::model::media::MediaKind;
use crate::model::project::{
    Clip, ClipOpError, ClipSpec, LinkPolicy, Material, MediaPlace, NewTrackPlace, OccupiedSpot,
    Placement, Project, Seating, SourceEdit, Speed, TakenSpot, Track,
};
use crate::timeline::snap;
use crate::ui::timeline::gesture::EditModes;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};
// Импортируем форматирование времени: подпись предпросмотра та же, что у линейки.
use crate::state::format_timecode_short;
// Импортируем раскладку строк и область кадра: время и дорожка считаются ими же.
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::ui::timeline::rows::TrackRows;

// Прозрачность заливки предпросмотра: видно и плашку, и документ под ней.
const PREVIEW_FILL_ALPHA: u8 = 90;
// Толщина рамки предпросмотра.
const PREVIEW_STROKE: f32 = 2.0;
// Отступ подписи предпросмотра от верхней кромки плашки.
const LABEL_INSET: f32 = 4.0;
// Высота плашки предпросмотра относительно дорожки.
const PREVIEW_HEIGHT_RATIO: f32 = 0.8;

/// Материал в руке: файл или составной клип.
struct Dragged {
    material: Material,
    /// Картинка главнее звука: по ней выбирается дорожка.
    kind: MediaKind,
    seating: Seating,
    duration: Time,
}

impl Dragged {
    /// `None` — материала в проекте уже нет.
    fn find(document: &Project, material: Material) -> Option<Self> {
        let (kind, duration) = match material {
            Material::Media(media) => {
                let source = document.media_source(media)?;
                (source.kind(), source.duration())
            }
            Material::Compound(compound) => {
                let compound = document.compound(compound)?;
                (compound.streams().primary(), compound.length())
            }
        };
        Some(Self {
            material,
            kind,
            seating: document.seating_of_material(material, kind),
            duration,
        })
    }
}

// Всё, что нужно приёму: геометрия кадра, окно времени, строки дорожек и документ.
pub(super) struct DropContext<'a> {
    // Области кадра: колонка заголовков, область времени, линейка и дорожки.
    pub frame: TimelineFrame,
    // Видимое окно времени: единственный перевод время→пиксели.
    pub view: TimelineView,
    // Вертикальная раскладка дорожек: по ней курсор находит свою строку.
    pub rows: TrackRows<'a>,
    // Документ проекта: только чтение.
    pub document: &'a Project,
    /// Прилипание, магнит и связь: бросок слушается тех же кнопок, что и правки мышью.
    pub modes: EditModes,
    pub playhead: Time,
    pub theme: &'a AppTheme,
}

/// Что лежит под местом нового клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Beneath {
    Nothing,
    /// Другой клип: настройка велит его затереть.
    Cleared,
}

// Что перенос даст на таймлайне: куда клип встанет и чем это кончится.
enum DropTarget {
    /// Магнит главной дорожки: материал встаёт на склейку, остальное раздвигается.
    Insert {
        track: crate::model::ids::TrackId,
        at: Time,
    },
    // Клип встанет на существующую дорожку.
    Existing {
        // Дорожка, принимающая материал.
        track: crate::model::ids::TrackId,
        // Начало клипа на таймлайне.
        at: Time,
        /// Затрёт ли он то, что там лежит.
        beneath: Beneath,
    },
    // Клип встанет на новую дорожку: дорожки этого вида под курсором нет.
    NewTrack {
        // Начало клипа на таймлайне.
        at: Time,
        /// Место новой дорожки среди остальных.
        place: NewTrackPlace,
    },
    // Перенос невозможен: причина объясняется словами.
    Refused(ClipOpError),
}

// Обслуживаем приём переноса: предпросмотр на кадре и команда на отпускании.
pub(super) fn show(
    // Место отрисовки: содержимое прокрутки дорожек.
    ui: &mut Ui,
    // Всё, что нужно приёму.
    ctx: DropContext<'_>,
    // Действия кадра: панель собирает их, а применяет владелец документа.
    actions: &mut Vec<TimelineAction>,
) {
    // Область приёма: область времени по всей высоте содержимого прокрутки.
    let area = drop_area(ctx.frame, ctx.rows);
    // Пустая область (схлопнутая панель) ввод не принимает.
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return;
    }
    // Приёмник реагирует на положение курсора и отпускание кнопки.
    let response = ui.interact(
        area,
        ui.make_persistent_id("timeline_media_drop"),
        Sense::hover(),
    );
    // Материал, который держат над таймлайном: чужие payload сюда не доходят.
    let Some(dragged) = response.dnd_hover_payload::<DraggedMaterial>() else {
        // Ничего не тянут: приёмник молчит.
        return;
    };
    // Источник материала обязан быть в документе: карточка переносит только его адрес.
    let Some(source) = Dragged::find(ctx.document, dragged.0) else {
        return;
    };
    // Положение курсора берётся из ввода, а не у отклика: пока тянут карточку, `hovered`
    // у приёмника ложно, и координату отклик не отдаёт.
    let Some(pointer) = pointer_in_content(ui, ctx.frame, ctx.rows) else {
        // Курсора нет (ввод с клавиатуры): предпросмотр не рисуется.
        return;
    };
    // Считаем, что перенос даст на таймлайне.
    let target = resolve_target(&ctx, pointer, &source);
    // Рисуем предпросмотр: он показывает время, дорожку и вердикт.
    draw_preview(ui, &ctx, pointer, &source, &target);
    // Отпускание кнопки — единственный момент, когда перенос меняет документ.
    if response.dnd_release_payload::<DraggedMaterial>().is_none() {
        // Материал ещё держат: документ не меняется.
        return;
    }
    // Собираем описание нового клипа: имя источника, его материал и скорость обычная.
    // Место за концом времени описать нельзя: такой бросок ничего не ставит.
    let Some(spec) = clip_spec(ctx.document, &source, &target) else {
        return;
    };
    // Разбираем цель переноса: команда собирается по ней.
    match target {
        DropTarget::Insert { at, .. } => {
            actions.push(
                EditorAction::Command(EditorCommand::PlaceSource {
                    material: source.material,
                    edit: SourceEdit::Insert,
                    at,
                    links: LinkPolicy::of(ctx.modes.linked),
                })
                .into(),
            );
        }
        // Клип встаёт на существующую дорожку.
        DropTarget::Existing { track, at, beneath } => {
            let (range, _) = clip_geometry(&source, at);
            // Вставка идёт командой: она же проверит место ещё раз перед записью.
            let insert = EditorCommand::InsertMedia {
                spec,
                place: MediaPlace::Track(track),
            };
            let command = match beneath {
                Beneath::Nothing => insert,
                Beneath::Cleared => EditorCommand::Group(vec![
                    EditorCommand::ClearSpot {
                        spot: TakenSpot { track, range },
                        keep: Vec::new(),
                        links: LinkPolicy::of(ctx.modes.linked),
                    },
                    insert,
                ]),
            };
            actions.push(EditorAction::Command(command).into());
        }
        // Клип встаёт на новую дорожку: дорожка и клип — одна правка.
        DropTarget::NewTrack { place, .. } => {
            // Вставка на новую дорожку идёт той же командой монтажа.
            actions.push(
                EditorAction::Command(EditorCommand::InsertMedia {
                    spec,
                    place: MediaPlace::NewTrack(place),
                })
                .into(),
            );
        }
        // Перенос отклонён: панель уже показала причину, а документ не меняется.
        DropTarget::Refused(_) => {}
    }
}

// Считаем положение курсора в координатах содержимого прокрутки дорожек.
//
// Курсор приходит в экранных точках, а строки дорожек живут в координатах содержимого:
// первая строка начинается от `rows.span(0).min`, а не от кромки панели. Разница между ними
// и есть смещение прокрутки, поэтому она прибавляется к экранной вертикали. Горизонталь
// совпадает: дорожки прокручиваются только по вертикали.
fn pointer_in_content(
    // Место отрисовки: у него берётся контекст ввода.
    ui: &Ui,
    // Области кадра: по ним считается смещение прокрутки.
    frame: TimelineFrame,
    // Раскладка строк: по ней берётся верх содержимого.
    rows: TrackRows<'_>,
) -> Option<Pos2> {
    // Экранное положение курсора: оно есть и во время перетаскивания.
    let screen = ui.ctx().input(|input| input.pointer.hover_pos())?;
    // Верх содержимого прокрутки в его собственных координатах.
    let content_top = rows
        .span(0)
        .map(|span| span.min)
        .unwrap_or(frame.tracks().min.y);
    // Смещение прокрутки: разница между содержимым и экраном.
    let offset = content_top - frame.tracks().min.y;
    // Переводим экранную вертикаль в координаты содержимого.
    Some(Pos2::new(screen.x, screen.y + offset))
}

// Считаем область приёма: область времени по всей высоте содержимого прокрутки.
fn drop_area(frame: TimelineFrame, rows: TrackRows<'_>) -> Rect {
    // Верх берём у первой строки, а если дорожек нет — у верха области дорожек.
    let top = rows
        .span(0)
        .map(|span| span.min)
        .unwrap_or(frame.tracks().min.y);
    // Низ не короче видимой части панели: перенос работает и ниже последней дорожки.
    let bottom = (frame.tracks().min.y + rows.total_height()).max(frame.tracks().max.y);
    // Область времени идёт от верхней кромки до нижней.
    Rect::from_x_y_ranges(frame.clips_x(), egui::Rangef::new(top, bottom))
}

// Считаем цель переноса по положению курсора.
fn resolve_target(
    // Геометрия, документ и раскладка строк.
    ctx: &DropContext<'_>,
    // Положение курсора.
    pointer: Pos2,
    // Источник переносимого материала.
    source: &Dragged,
) -> DropTarget {
    // Время на таймлайне: считает то же окно времени, что у линейки.
    if let Material::Compound(compound) = source.material
        && let Err(reason) = ctx.document.ensure_compound_fits(compound)
    {
        return DropTarget::Refused(reason);
    }
    let pointed = clamp_start(ctx.frame.time_at_screen_x(ctx.view, pointer.x));
    if let Some(target) = magnet_target(ctx, pointer, pointed, source) {
        return target;
    }
    let at = snapped_start(ctx, pointed, source.duration);
    let new_track = ctx.document.place_for_new_track(source.seating.home());
    // Дорожка под курсором: строки дорожек знают свои границы.
    let Some(index) = ctx.rows.index_at(pointer.y) else {
        // Дорожки под курсором нет: клип встанет на новую дорожку.
        return DropTarget::NewTrack {
            // Время берётся у курсора, а не у начала проекта.
            at,
            place: new_track,
        };
    };
    // Дорожка под курсором.
    let Some(track) = ctx.document.tracks().get(index) else {
        // Раскладка знает строку, которой нет в документе: считаем, что дорожки нет.
        return DropTarget::NewTrack {
            // Время берётся у курсора.
            at,
            place: new_track,
        };
    };
    // Считаем время клипа: длительность материала делится на обычную скорость.
    let (target, duration) = clip_geometry(source, at);
    let (target, duration) = match pressed(ctx, track, source, target) {
        Some(start) => clip_geometry(source, start),
        None => (target, duration),
    };
    // Проверяем место тем же правилом, что и команда вставки.
    match ctx
        .document
        .plan_insert(track.id(), source.seating, target.start(), duration)
    {
        // Место свободно: клип встанет на эту дорожку.
        Placement::Free => on_track(ctx, track.id(), target),
        Placement::Blocked { .. } if ctx.modes.occupied == OccupiedSpot::Replaces => {
            on_track(ctx, track.id(), target)
        }
        // Место занято: предлагаем новую дорожку того же вида.
        Placement::Blocked { .. } => DropTarget::NewTrack {
            // Время берётся у курсора.
            at: clamp_start(target.start()),
            // Занятый клип остаётся под новым, а не закрывает его.
            place: match source.kind {
                MediaKind::Video => NewTrackPlace::Above(track.id()),
                MediaKind::Audio => new_track,
            },
        },
        // Правка не описывает монтаж: причина объясняется словами.
        Placement::Refused(error) => match error {
            // Вид дорожки не подходит материалу: клип ищет дорожку своего вида.
            ClipOpError::TrackKindMismatch => DropTarget::NewTrack {
                // Время берётся у курсора.
                at: clamp_start(target.start()),
                place: new_track,
            },
            // Остальные причины — отказ: дорожка заперта, время отрицательное и так далее.
            other => DropTarget::Refused(other),
        },
    }
}

/// Клип встаёт на дорожку, а если под ним занято — обходит занятое или затирает его.
fn on_track(ctx: &DropContext<'_>, track: TrackId, range: TimeRange) -> DropTarget {
    let at = range.start();
    let free = ctx.document.row_for_new(track, range);
    match (ctx.modes.occupied, free) {
        (OccupiedSpot::Replaces, free) => DropTarget::Existing {
            track,
            at,
            beneath: if free == Ok(track) {
                Beneath::Nothing
            } else {
                Beneath::Cleared
            },
        },
        (OccupiedSpot::GoesAside, Ok(track)) => DropTarget::Existing {
            track,
            at,
            beneath: Beneath::Nothing,
        },
        (OccupiedSpot::GoesAside, Err(place)) => DropTarget::NewTrack { at, place },
    }
}

/// Начало клипа, который лишь задел соседа краем: вплотную к нему.
fn pressed(
    ctx: &DropContext<'_>,
    track: &Track,
    source: &Dragged,
    range: TimeRange,
) -> Option<Time> {
    let is_wanted = ctx.modes.snapping && ctx.modes.occupied == OccupiedSpot::GoesAside;
    if !is_wanted || !source.seating.accepts(track.kind()) {
        return None;
    }
    let reach = ctx.view.visible_span(ctx.modes.press_px);
    ctx.document.pressed_start(track.id(), range, &[], reach)
}

/// Место на главной дорожке, пока включён магнит: он не оставляет дыр и ничего не перекрывает.
///
/// Первый клип встаёт в начало, клип после последнего — встык к нему, а брошенный на другой
/// клип — на ближнюю к указателю склейку. В имеющуюся дыру материал ложится как обычно.
fn magnet_target(
    ctx: &DropContext<'_>,
    pointer: Pos2,
    pointed: Time,
    source: &Dragged,
) -> Option<DropTarget> {
    if !ctx.modes.magnet || source.kind != MediaKind::Video {
        return None;
    }
    let Some(main) = ctx.document.main_track() else {
        return Some(DropTarget::NewTrack {
            at: Time::ZERO,
            place: ctx.document.place_for_new_track(source.seating.home()),
        });
    };
    let track = ctx.document.tracks().get(ctx.rows.index_at(pointer.y)?)?;
    if track.id() != main || track.locked() {
        return None;
    }
    let end = track.clips().iter().map(Clip::end).max();
    if pointed >= end.unwrap_or(Time::ZERO) {
        return Some(DropTarget::Insert {
            track: main,
            at: end.unwrap_or(Time::ZERO),
        });
    }
    let covered = track
        .clips()
        .iter()
        .find(|clip| clip.start() <= pointed && pointed < clip.end())?;
    let to_start = pointed.ticks() - covered.start().ticks();
    let to_end = covered.end().ticks() - pointed.ticks();
    let at = if to_start <= to_end {
        covered.start()
    } else {
        covered.end()
    };
    Some(DropTarget::Insert { track: main, at })
}

/// Начало клипа с учётом прилипания: к цели тянется тот его край, который к ней ближе.
fn snapped_start(ctx: &DropContext<'_>, start: Time, duration: Time) -> Time {
    let on_grid = ctx
        .document
        .settings()
        .frame_rate()
        .nearest_frame_start(start);
    if !ctx.modes.snapping {
        return on_grid;
    }
    let targets = snap::targets(ctx.document, ctx.playhead, &[]);
    let pull = |edge: Time| {
        let snapped = snap::snap_time(ctx.view, edge, &targets, ctx.modes.snap_threshold_px);
        snapped
            .target
            .map(|target| target.at.ticks() - edge.ticks())
    };
    let end = Time::from_ticks(start.ticks().saturating_add(duration.ticks()));
    let correction = [pull(start), pull(end)]
        .into_iter()
        .flatten()
        .min_by_key(|shift| shift.abs());
    match correction {
        Some(shift) => clamp_start(Time::from_ticks(start.ticks().saturating_add(shift))),
        None => on_grid,
    }
}

// Считаем начало и длительность нового клипа.
fn clip_geometry(source: &Dragged, at: Time) -> (TimeRange, Time) {
    // Обычная скорость: перенос не меняет материал.
    let speed = Speed::NORMAL;
    // Длительность клипа на таймлайне: длительность материала при обычной скорости.
    let duration = source.duration.divided_saturating(speed.ratio());
    // Начало не может быть отрицательным.
    let start = clamp_start(at);
    // Полуоткрытый интервал нового клипа.
    let end = Time::from_ticks(start.ticks().saturating_add(duration.ticks()));
    // Отдаём интервал и длительность: интервал нужен описанию, длительность — проверке места.
    (TimeRange::assume(start, end), duration)
}

// Не даём началу клипа уйти левее нуля.
fn clamp_start(at: Time) -> Time {
    // Документ не знает отрицательного времени.
    if at.is_negative() { Time::ZERO } else { at }
}

// Собираем описание нового клипа по цели переноса.
fn clip_spec(document: &Project, source: &Dragged, target: &DropTarget) -> Option<ClipSpec> {
    let at = match target {
        DropTarget::Existing { at, .. }
        | DropTarget::Insert { at, .. }
        | DropTarget::NewTrack { at, .. } => *at,
        // Отказ ничего не ставит: время здесь ни на что не влияет.
        DropTarget::Refused(_) => Time::ZERO,
    };
    document.whole_clip(source.material, at).ok()
}

// Рисуем предпросмотр переноса: плашку на месте клипа и подпись с временем и дорожкой.
fn draw_preview(
    // Место отрисовки.
    ui: &mut Ui,
    // Геометрия, документ и раскладка строк.
    ctx: &DropContext<'_>,
    // Положение курсора.
    pointer: Pos2,
    // Источник переносимого материала.
    source: &Dragged,
    // Цель переноса: по ней выбираются цвет, место и слова.
    target: &DropTarget,
) {
    // Время и строка дорожки берутся у цели переноса.
    let (at, row_index) = match target {
        // Клип встаёт на существующую дорожку: строка берётся по её месту в списке.
        DropTarget::Existing { track, at, .. } | DropTarget::Insert { track, at } => (
            *at,
            ctx.document
                .tracks()
                .iter()
                .position(|candidate| candidate.id() == *track),
        ),
        // Клип встаёт на новую дорожку: предпросмотр идёт по строке под курсором.
        DropTarget::NewTrack { at, .. } => (*at, ctx.rows.index_at(pointer.y)),
        // Отклонённый перенос показывается на строке под курсором.
        DropTarget::Refused(_) => (
            clamp_start(ctx.frame.time_at_screen_x(ctx.view, pointer.x)),
            ctx.rows.index_at(pointer.y),
        ),
    };
    // Считаем плашку предпросмотра.
    let Some(rect) = preview_rect(
        ctx,
        at,
        source,
        row_index.map(|index| index as f32),
        pointer,
    ) else {
        // Место предпросмотра не найдено: рисовать нечего.
        return;
    };
    // Живописец области времени: фигуры не выходят за её пределы.
    let painter = ui.painter_at(ctx.frame.clips());
    // Цвет предпросмотра: зелёный у возможного переноса, красный у отклонённого.
    let color = match target {
        // Клип встанет на дорожку: перенос возможен.
        DropTarget::Existing { .. } | DropTarget::Insert { .. } | DropTarget::NewTrack { .. } => {
            ctx.theme.accent
        }
        // Перенос отклонён: причина будет подписана.
        DropTarget::Refused(_) => ctx.theme.conflict,
    };
    // Заливка плашки полупрозрачная: под ней видно, что было на дорожке.
    painter.rect_filled(rect, 3.0, color.gamma_multiply_u8(PREVIEW_FILL_ALPHA));
    // Рамка плашки: она показывает будущие границы клипа.
    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(PREVIEW_STROKE, color),
        StrokeKind::Inside,
    );
    // Подпись лежит на своей плашке: под ней может оказаться имя клипа, поверх которого ведут.
    let label = painter.layout_no_wrap(
        preview_label(ctx, at, row_index, source, target),
        FontId::proportional(10.5),
        ctx.theme.overlay_text,
    );
    let corner = rect.left_top() + egui::Vec2::splat(LABEL_INSET);
    let backing = Rect::from_min_size(corner, label.size()).expand(2.0);
    painter.rect_filled(backing, 2.0, ctx.theme.overlay_bg);
    painter.galley(corner, label, ctx.theme.overlay_text);
}

// Собираем подпись предпросмотра: время и дорожка назначения.
fn preview_label(
    // Геометрия и документ.
    ctx: &DropContext<'_>,
    // Начало клипа.
    at: Time,
    // Номер строки дорожки.
    _row_index: Option<usize>,
    // Источник переносимого материала: по нему виден вид будущей дорожки.
    source: &Dragged,
    // Цель переноса.
    target: &DropTarget,
) -> String {
    // Время показывается тем же форматом, что и близкие подписи.
    let time = format_timecode_short(at);
    // Разбираем цель переноса: слова зависят от неё.
    match target {
        // Клип встаёт на существующую дорожку: называем её подпись.
        DropTarget::Existing { track, beneath, .. } => {
            // Имя дорожки берётся у документа.
            let name = ctx
                .document
                .tracks()
                .iter()
                .find(|candidate| candidate.id() == *track)
                .map(|candidate| candidate.name())
                // Дорожка исчезла между расчётом и подписью: подпись остаётся честной.
                .unwrap_or("?");
            // Подпись называет время и дорожку.
            match beneath {
                Beneath::Nothing => format!("{time} · {name}"),
                Beneath::Cleared => format!("{time} · {name} · replace"),
            }
        }
        // Клип встаёт на новую дорожку: говорим об этом прямо.
        DropTarget::Insert { .. } => format!("{time} · insert"),
        DropTarget::NewTrack { .. } => {
            // Вид новой дорожки определяет материал клипа, а не строка под курсором.
            let kind = source.seating.home().label();
            // Подпись называет время и вид новой дорожки.
            format!("{time} · new {kind} track")
        }
        // Перенос отклонён: называем причину словами интерфейса.
        DropTarget::Refused(error) => {
            // Причина переводится тем же текстом, что и в служебной полосе.
            format!("{time} · {}", crate::ui::notices::clip_error_text(*error))
        }
    }
}

// Считаем прямоугольник плашки предпросмотра.
fn preview_rect(
    // Геометрия, документ и раскладка строк.
    ctx: &DropContext<'_>,
    // Начало клипа.
    at: Time,
    // Источник переносимого материала.
    source: &Dragged,
    // Строка дорожки: у новой дорожки берётся строка якоря.
    row_index: Option<f32>,
    // Положение курсора: им выбирается строка, если номер не пришёл.
    pointer: Pos2,
) -> Option<Rect> {
    // Считаем границы клипа по времени.
    let (timeline, _) = clip_geometry(source, at);
    // Переводим время в координаты тем же окном, что у клипов.
    let x = egui::Rangef::new(
        ctx.frame.screen_x(ctx.view, timeline.start()),
        ctx.frame.screen_x(ctx.view, timeline.end()),
    );
    // Ширина плашки не нулевая: у очень короткого материала остаётся читаемая полоска.
    let x = if x.span() < 3.0 {
        // Расширяем плашку вправо на три точки.
        egui::Rangef::new(x.min, x.min + 3.0)
    } else {
        // Настоящие границы клипа.
        x
    };
    // Строка дорожки берётся по номеру, а если номера нет — по курсору.
    let span = match row_index {
        // Номер строки известен: берём её границы.
        Some(index) => ctx.rows.span(index as usize),
        // Номера нет: строка определяется положением курсора.
        None => ctx
            .rows
            .index_at(pointer.y)
            .and_then(|index| ctx.rows.span(index)),
    };
    // Вертикальные границы плашки: строка дорожки или видимая часть панели.
    let y = match span {
        // Строка найдена: плашка идёт по её вертикали с отступом.
        Some(span) => {
            // Отступ сверху и снизу делает плашку похожей на клип.
            let inset = span.span() * (1.0 - PREVIEW_HEIGHT_RATIO) / 2.0;
            // Границы плашки внутри строки.
            egui::Rangef::new(span.min + inset, span.max - inset)
        }
        // Строки нет: плашка рисуется у курсора узкой полосой.
        None => egui::Rangef::new(pointer.y - 12.0, pointer.y + 12.0),
    };
    // Собираем прямоугольник плашки предпросмотра.
    Some(Rect::from_x_y_ranges(x, y))
}

// Тесты приёма переноса: цель считается по документу, а не по желанию панели.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля приёма.
    use super::*;
    use crate::test_support::DirectEdits;
    // Импортируем тип дорожки: сценарии различают видео и звук.
    use crate::model::media::MediaKind;
    // Импортируем настройки проекта: документ теста собирается честно.
    use crate::model::project::TrackKind;
    use crate::model::settings::ProjectSettings;

    // Документ с одной видеодорожкой и одним источником.
    fn document_with_track() -> (Project, crate::model::ids::MediaId) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка нужна, чтобы перенос нашёл место.
        project.add_track(TrackKind::Video, "V1");
        // Источник материала длится десять секунд.
        let source = project
            .add_media_source("clip.mp4", MediaKind::Video, seconds(10.0))
            .expect("источник теста добавляется");
        // Отдаём документ и источник.
        (project, source)
    }

    // Собираем время из секунд.
    fn seconds(value: f64) -> Time {
        // Тестовое время конечно, поэтому перевод не может отказать.
        Time::try_from_secs_f64(value).expect("тестовое время конечно")
    }

    // Проверяем, что материал встаёт на дорожку своего вида.
    #[test]
    fn material_lands_on_a_matching_track() {
        // Документ с видеодорожкой и видеоисточником.
        let (project, source) = document_with_track();
        // Источник читается из документа, как это делает приём.
        let media = &Dragged::find(&project, Material::Media(source)).expect("источник на месте");
        // Считаем геометрию клипа и проверяем место.
        let (timeline, duration) = clip_geometry(media, seconds(2.0));
        // Начало клипа то же, что просили.
        assert_eq!(timeline.start(), seconds(2.0));
        // Длительность совпадает с материалом при обычной скорости.
        assert_eq!(duration, seconds(10.0));
        // Место на видеодорожке свободно.
        assert!(
            project
                .plan_insert(
                    project.tracks()[0].id(),
                    Seating::of_stream(media.kind),
                    timeline.start(),
                    duration
                )
                .is_free()
        );
    }

    // Проверяем, что звуковой материал не встаёт на видеодорожку.
    #[test]
    fn audio_does_not_fit_a_video_track() {
        // Документ с видеодорожкой.
        let (mut project, _) = document_with_track();
        // Добавляем звуковой источник.
        let audio = project
            .add_media_source("voice.wav", MediaKind::Audio, seconds(4.0))
            .expect("звуковой источник добавляется");
        // Источник читается из документа.
        let media = project.media_source(audio).expect("источник на месте");
        // Проверяем место на видеодорожке.
        let placement = project.plan_insert(
            project.tracks()[0].id(),
            Seating::of_stream(media.kind()),
            Time::ZERO,
            media.duration(),
        );
        // Вид дорожки не подходит материалу.
        assert_eq!(
            placement,
            Placement::Refused(ClipOpError::TrackKindMismatch)
        );
    }

    // Проверяем, что занятое место на главной дорожке не обещает вставку.
    #[test]
    fn occupied_spot_is_not_free() {
        // Документ с видеодорожкой и источником.
        let (mut project, source) = document_with_track();
        // Ставим первый клип с нуля на четыре секунды.
        let track = project.tracks()[0].id();
        // Описание первого клипа.
        let spec = ClipSpec::media(
            "clip.mp4",
            source,
            TimeRange::new(Time::ZERO, seconds(4.0))
                .expect("интервал теста задан концом позже начала"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Клип встаёт на дорожку.
        project
            .add_clip(track, spec)
            .expect("клип теста добавляется");
        // Источник читается из документа.
        let media = &Dragged::find(&project, Material::Media(source)).expect("источник на месте");
        // Место второго клипа внутри первого занято.
        let placement = project.plan_insert(
            track,
            Seating::of_stream(media.kind),
            seconds(2.0),
            seconds(3.0),
        );
        // Причина отказа называет мешающий клип.
        assert!(matches!(placement, Placement::Blocked { .. }));
    }

    // Проверяем, что описание клипа берёт материал из источника, а не копирует его.
    #[test]
    fn clip_spec_points_at_the_source() {
        // Документ с источником.
        let (project, source) = document_with_track();
        // Источник читается из документа.
        let media = &Dragged::find(&project, Material::Media(source)).expect("источник на месте");
        // Собираем описание клипа по цели переноса на существующую дорожку.
        let target = DropTarget::Existing {
            // Дорожка назначения.
            track: project.tracks()[0].id(),
            // Начало клипа.
            at: seconds(3.0),
            beneath: Beneath::Nothing,
        };
        // Описание ссылается на источник, а не несёт его данные.
        let spec = clip_spec(&project, media, &target).expect("место описано");
        // Собираем документ по описанию: клип встаёт на дорожку.
        let mut project = project;
        // Клип встаёт на дорожку.
        let clip = project
            .add_clip(project.tracks()[0].id(), spec)
            .expect("клип по описанию добавляется");
        // Клип ссылается на тот же источник: второй объект источника не заводится.
        let placed = project.clip(clip).expect("клип на месте");
        assert_eq!(placed.media_source(), Some(source));
        // Повторное использование источника не дублирует его в документе.
        assert_eq!(project.media_sources().len(), 1);
    }
}
