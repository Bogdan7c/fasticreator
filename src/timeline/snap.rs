//! Прилипание времени к границам клипов, плейхеду и маркерам.
//!
//! Порог прилипания задаётся в **экранных точках**, а не во времени: он про руку пользователя.
//! Поэтому при любом масштабе «почти попал» означает одно и то же расстояние на экране, а время
//! допуска переводится через масштаб окна времени ([`TimelineView`]). Если бы порог хранился во
//! времени, на крупном масштабе прилипание промахивалось бы, а на мелком — хватало половину
//! проекта.
//!
//! Сравнение идёт в **тиках**, а не в пикселях: так результат не зависит от дробных вычислений
//! и не дрожит между кадрами. Правило выбора среди близких целей жёсткое и полное:
//! 1. меньше расстояние в тиках;
//! 2. при равном расстоянии — меньше вес вида цели ([`SnapKind::weight`]);
//! 3. при равном весе — раньше по времени.
//!
//! Две одинаковые по времени цели неразличимы, поэтому третий шаг доводит выбор до одного ответа.
//!
//! Модуль не знает про egui и ничего не меняет: он переводит время в «прилипшее» время.

// Импортируем документ: из него собирается список целей.
use crate::model::project::Project;
// Импортируем устойчивый идентификатор клипа: свои границы при перетаскивании не притягивают.
use crate::model::ids::ClipId;
// Импортируем точное время и полуоткрытые интервалы: границы клипа задают прилипание.
use crate::model::time::{TICKS_PER_SECOND, Time, TimeRange};
// Импортируем окно времени: через него экранный порог переводится во время.
use crate::timeline::view::TimelineView;

// Что именно притянуло время: вид цели нужен для порядка выбора и для объяснения пользователю.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapKind {
    // Плейхед: активная точка проекта, поэтому при равном расстоянии она важнее всего.
    Playhead,
    // Начало или конец клипа: границы материала на таймлайне.
    ClipEdge,
    // Маркер линейки: заметка пользователя, она уступает границам клипов.
    Marker,
}

// Реализация веса вида цели.
impl SnapKind {
    // Меньший вес важнее: так плейхед выигрывает у границы клипа на том же расстоянии.
    const fn weight(self) -> u8 {
        // Веса по возрастанию важности вида.
        match self {
            // Плейхед важнее всех: он показывает текущую точку проекта.
            Self::Playhead => 0,
            // Границы клипов идут вторыми.
            Self::ClipEdge => 1,
            // Маркеры уступают содержимому таймлайна.
            Self::Marker => 2,
        }
    }
}

// Цель прилипания: точка времени, к которой может притянуться правка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapTarget {
    // Вид цели: по нему выбирается победитель среди равных расстояний.
    pub kind: SnapKind,
    // Время цели на таймлайне.
    pub at: Time,
}

// Результат прилипания: к чему притянулось время и притянулось ли вообще.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapResult {
    // Время после прилипания: без цели оно совпадает с запрошенным.
    pub at: Time,
    // Выбранная цель: интерфейс рисует по ней направляющую линию.
    pub target: Option<SnapTarget>,
}

// Собираем цели прилипания из документа: границы клипов, плейхед и маркеры линейки.
//
// Свои границы в список не попадают: клип, который тянут, притягивался бы к самому себе,
// и правка застыла бы на месте. Исключаются все клипы активного жеста.
pub fn targets(
    // Документ: из него берутся границы клипов и маркеры.
    document: &Project,
    // Время плейхеда: активная точка проекта.
    playhead: Time,
    // Клипы, чьи границы не должны притягивать: они и есть двигаемая правка.
    exclude: &[ClipId],
) -> Vec<SnapTarget> {
    // Основной набор: границы клипов и плейхед.
    let mut collected = targets_without_markers(document, playhead, exclude);
    // Маркеры линейки для клипов и плейхеда — такие же цели, как границы материала.
    collected.extend(document.markers().iter().map(|marker| SnapTarget {
        // Цель — заметка пользователя на линейке.
        kind: SnapKind::Marker,
        // Время маркера.
        at: marker.at(),
    }));
    // Отдаём полный набор целей.
    collected
}

// Собираем цели прилипания без маркеров линейки: только плейхед и границы клипов.
//
// Такой набор нужен тому, кто двигает сам маркер: его прежнее место стало бы целью для него
// самого, и жест шёл бы рывками, а чужой маркер в том же кадре команда вовсе отклоняет
// (`MarkerOpError::DuplicateInFrame`).
pub fn targets_without_markers(
    // Документ: из него берутся границы клипов.
    document: &Project,
    // Время плейхеда: активная точка проекта.
    playhead: Time,
    // Клипы, чьи границы не должны притягивать: они и есть двигаемая правка.
    exclude: &[ClipId],
) -> Vec<SnapTarget> {
    // Начинаем список с плейхеда: он есть всегда и стоит первым по важности.
    let mut targets = vec![SnapTarget {
        // Плейхед — активная точка.
        kind: SnapKind::Playhead,
        // Время плейхеда.
        at: playhead,
    }];
    // Начало монтажа тянет к себе так же, как граница клипа: первый клип не должен
    // остановиться в паре кадров от нуля.
    targets.push(SnapTarget {
        kind: SnapKind::ClipEdge,
        at: Time::ZERO,
    });
    // Добавляем границы клипов всех дорожек.
    for track in document.tracks() {
        // Перебираем клипы дорожки в порядке времени.
        for clip in track.clips() {
            // Клипы активного жеста не притягивают.
            if exclude.contains(&clip.id()) {
                // Пропускаем двигаемый клип.
                continue;
            }
            // Начало клипа — цель прилипания.
            targets.push(SnapTarget {
                // Граница материала на таймлайне.
                kind: SnapKind::ClipEdge,
                // Начало клипа.
                at: clip.start(),
            });
            // Конец клипа — тоже цель: клипы ставят встык.
            targets.push(SnapTarget {
                // Граница материала на таймлайне.
                kind: SnapKind::ClipEdge,
                // Конец клипа.
                at: clip.end(),
            });
        }
    }
    // Отдаём набор без маркеров: он же служит основой полного набора.
    targets
}

/// Ближе ли правке вернуться на своё место, чем дойти до цели.
///
/// Рука дрогнула на пару точек или вернула клип обратно: его не должно утянуть к цели,
/// которая просто оказалась в пределах порога.
pub fn home_is_closer(requested_shift: Time, snapped_shift: Time) -> bool {
    let pull = snapped_shift.ticks().abs_diff(requested_shift.ticks());
    requested_shift.ticks().unsigned_abs() <= pull
}

// Прилипаем время к ближайшей цели в пределах порога.
//
// Порог приходит в экранных точках и переводится через масштаб окна времени: на любом масштабе
// «почти попал» означает одно и то же расстояние на экране.
pub fn snap_time(
    // Видимое окно времени: через него порог переводится во время.
    view: TimelineView,
    // Запрошенное время правки.
    requested: Time,
    // Цели прилипания в порядке сбора.
    targets: &[SnapTarget],
    // Порог прилипания в экранных точках.
    threshold_pixels: f32,
) -> SnapResult {
    // Переводим экранный порог в тики: сравнение идёт в точном времени, а не в пикселях.
    // Порог неотрицателен, поэтому его можно сравнивать с расстоянием без знака.
    let tolerance = u64::try_from(tolerance_ticks(view, threshold_pixels)).unwrap_or(0);
    // Ищем лучшую цель по правилу выбора: расстояние, затем вес вида, затем время.
    let mut best: Option<(u64, SnapTarget)> = None;
    // Перебираем цели прилипания.
    for target in targets {
        // Расстояние до цели в тиках: модуль разности, без переполнения на границах i64.
        let distance = target.at.ticks().abs_diff(requested.ticks());
        // Слишком далёкая цель не притягивает время.
        if distance > tolerance {
            // Пропускаем далёкую цель.
            continue;
        }
        // Сравниваем с текущим победителем.
        let better = match best {
            // Победителя ещё нет: первая подходящая цель и становится им.
            None => true,
            // Победитель есть: сравниваем по трём правилам.
            Some((best_distance, best_target)) => {
                // Правило 1: меньше расстояние.
                if distance != best_distance {
                    distance < best_distance
                } else if target.kind.weight() != best_target.kind.weight() {
                    // Правило 2: при равном расстоянии важнее вид цели.
                    target.kind.weight() < best_target.kind.weight()
                } else {
                    // Правило 3: при равном весе берём ту цель, что раньше по времени.
                    target.at.ticks() < best_target.at.ticks()
                }
            }
        };
        // Запоминаем нового победителя.
        if better {
            // Расстояние в тиках и сама цель: по ним правило выбора не пересчитывается.
            best = Some((distance, *target));
        }
    }
    // Разбираем итог поиска: прилипание состоялось или времени не к чему притягиваться.
    match best {
        // Цель найдена: время встаёт точно на неё.
        Some((_, target)) => SnapResult {
            // Время правки становится временем цели.
            at: target.at,
            // Цель нужна интерфейсу для направляющей линии.
            target: Some(target),
        },
        // Целей рядом нет: время остаётся таким, каким его запросили.
        None => SnapResult {
            // Запрошенное время не меняется.
            at: requested,
            // Притягиваться не к чему.
            target: None,
        },
    }
}

// Переводим порог прилипания из экранных точек в тики.
//
// Экранный смысл порога и есть причина такого перевода: при мелком масштабе допуск во времени
// широкий, при крупном — узкий, а расстояние на экране остаётся одним и тем же.
pub fn tolerance_ticks(
    // Видимое окно времени: масштаб переводит точки в секунды.
    view: TimelineView,
    // Порог прилипания в экранных точках.
    threshold_pixels: f32,
) -> i64 {
    // Масштаб положителен по построению окна времени.
    let pixels_per_second = view.pixels_per_second() as f64;
    // Считаем секунды допуска: точки, делённые на масштаб.
    let seconds = (threshold_pixels.max(0.0) as f64) / pixels_per_second;
    // Переводим секунды в тики и округляем вниз: порог округляется в пользу пользователя.
    let ticks = seconds * TICKS_PER_SECOND as f64;
    // Ограничиваем значение границами i64: выдуманный порог не должен ломать расчёт.
    if !ticks.is_finite() {
        // Нечисловой порог означает «прилипания нет».
        return 0;
    }
    // Насыщаем на границах типа и отдаём целое число тиков.
    ticks.clamp(0.0, i64::MAX as f64) as i64
}

// Приводим сдвиг клипа к цели прилипания: к цели тянутся границы клипа, а сам клип едет за ними.
//
// Границы клипа приходят **на момент начала жеста**, а не из текущего документа: живой
// предпросмотр применяется к документу каждый кадр, поэтому «текущее место» уже сдвинуто,
// и прилипание считалось бы от него — цель каждый раз уезжала бы.
//
// Порог считается от обеих границ: пользователь тянет клип целиком, и прилипать должна любая
// из его сторон. Выигрывает та граница, чей сдвиг меньше, — иначе клип прыгал бы через цель.
// Граница, не нашедшая цели, в сравнении не участвует: иначе «нулевая поправка» не прилипшей
// границы перебивала бы настоящую цель.
pub fn snap_shift(
    // Видимое окно времени: через него порог переводится во время.
    view: TimelineView,
    // Прежний диапазон клипа: он не меняется правкой.
    before: TimeRange,
    // Запрошенный сдвиг правки.
    shift: Time,
    // Цели прилипания в порядке сбора.
    targets: &[SnapTarget],
    // Порог прилипания в экранных точках.
    threshold_pixels: f32,
) -> SnappedShift {
    // Начало клипа после правки.
    let requested_start = Time::from_ticks(before.start().ticks().saturating_add(shift.ticks()));
    // Конец клипа после правки: длительность правка не меняет.
    let requested_end = Time::from_ticks(before.end().ticks().saturating_add(shift.ticks()));
    // Прилипаем началом клипа: поправка считается от запрошенного начала.
    let by_start = edge_correction(view, requested_start, targets, threshold_pixels);
    // Прилипаем концом клипа: поправка считается от запрошенного конца.
    let by_end = edge_correction(view, requested_end, targets, threshold_pixels);
    // Выбираем границу с меньшей поправкой по модулю; при равенстве выигрывает начало клипа.
    let chosen = match (by_start, by_end) {
        // Обе границы нашли цель: берём ту, чей сдвиг меньше.
        (Some(start), Some(end)) => {
            // Сравниваем поправки по модулю.
            if end.shift.ticks().abs() < start.shift.ticks().abs() {
                Some(end)
            } else {
                Some(start)
            }
        }
        // Цель нашло только начало клипа.
        (Some(start), None) => Some(start),
        // Цель нашёл только конец клипа.
        (None, Some(end)) => Some(end),
        // Ни одна граница не нашла цель: прилипания нет.
        (None, None) => None,
    };
    // Разбираем выбор.
    match chosen {
        // Граница прилипла: сдвиг меняется на её поправку.
        Some(edge) => SnappedShift {
            // Итоговый сдвиг правки с насыщением на границе i64.
            shift: Time::from_ticks(shift.ticks().saturating_add(edge.shift.ticks())),
            // Цель нужна интерфейсу для направляющей линии.
            target: Some(edge.target),
        },
        // Прилипания не было: сдвиг остаётся запрошенным.
        None => SnappedShift {
            // Запрошенный сдвиг не меняется.
            shift,
            // Направляющей линии нет.
            target: None,
        },
    }
}

// Поправка сдвига от прилипания одной границы клипа.
struct EdgeCorrection {
    // Поправка, которую нужно прибавить к сдвигу правки.
    shift: Time,
    // Цель, к которой прилипла граница.
    target: SnapTarget,
}

// Прилипаем одну границу клипа и отдаём поправку сдвига.
fn edge_correction(
    // Видимое окно времени: через него порог переводится во время.
    view: TimelineView,
    // Запрошенное время границы после правки.
    requested: Time,
    // Цели прилипания в порядке сбора.
    targets: &[SnapTarget],
    // Порог прилипания в экранных точках.
    threshold_pixels: f32,
) -> Option<EdgeCorrection> {
    // Прилипаем границу к ближайшей цели.
    let snapped = snap_time(view, requested, targets, threshold_pixels);
    // Цель обязана быть названа: иначе граница не прилипла.
    let target = snapped.target?;
    // Поправка — разница между временем цели и запрошенным временем границы.
    Some(EdgeCorrection {
        // Поправка прибавляется к сдвигу правки.
        shift: Time::from_ticks(snapped.at.ticks().saturating_sub(requested.ticks())),
        // Цель нужна для направляющей линии и для проверки вида.
        target,
    })
}

// Итог прилипания сдвига клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnappedShift {
    // Сдвиг правки после прилипания.
    pub shift: Time,
    // Цель прилипания: интерфейс рисует по ней направляющую линию.
    pub target: Option<SnapTarget>,
}

// Тесты прилипания: порог, выбор цели и состав целей.
#[cfg(test)]
// Модуль тестов собирается только для cargo test и не требует окна.
mod tests {
    // Импортируем всё из родительского модуля прилипания.
    use super::*;
    use crate::test_support::DirectEdits;
    // Импортируем клип и описание клипа: документ теста собирается настоящими командами.
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;

    // Секунды теста в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Документ с двумя клипами на видеодорожке: второй стоит встык за первым.
    fn project_with_two_clips() -> (Project, ClipId, ClipId) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка несёт клипы.
        let track = project.add_track(TrackKind::Video, "V1");
        // Источник длится столько, сколько занимают оба клипа.
        let source = project
            .add_media_source("Shot", MediaKind::Video, secs(10.0))
            .expect("источник теста добавляется");
        // Первый клип занимает первые две секунды.
        let first = project
            .add_clip(
                track,
                ClipSpec::media(
                    "Shot",
                    source,
                    TimeRange::new(secs(0.0), secs(2.0)).expect("интервал верен"),
                    Time::ZERO,
                    crate::model::project::Speed::NORMAL,
                ),
            )
            .expect("клип теста добавляется");
        // Второй клип начинается там, где кончается первый.
        let second = project
            .add_clip(
                track,
                ClipSpec::media(
                    "Shot",
                    source,
                    TimeRange::new(secs(2.0), secs(4.0)).expect("интервал верен"),
                    Time::ZERO,
                    crate::model::project::Speed::NORMAL,
                ),
            )
            .expect("клип теста добавляется");
        // Возвращаем документ и оба клипа.
        (project, first, second)
    }

    // Проверяем приёмку шага: один и тот же экранный порог при разных масштабах.
    #[test]
    fn screen_threshold_means_the_same_distance_at_any_zoom() {
        // Два окна времени: мелкий и крупный масштаб.
        let coarse = TimelineView::new(Time::ZERO, 4.0);
        let fine = TimelineView::new(Time::ZERO, 200.0);
        // Порог в экранных точках один и тот же.
        let threshold = 8.0;
        // Допуск во времени у мелкого масштаба шире.
        let coarse_ticks = tolerance_ticks(coarse, threshold);
        let fine_ticks = tolerance_ticks(fine, threshold);
        assert!(
            coarse_ticks > fine_ticks,
            "мелкий масштаб обязан давать более широкий допуск: {coarse_ticks} против {fine_ticks}"
        );
        // Но на экране оба допуска дают одно и то же расстояние: ровно порог в точках.
        for view in [coarse, fine] {
            // Переводим допуск обратно в точки тем же масштабом.
            let pixels = view.width_of(Time::from_ticks(tolerance_ticks(view, threshold)));
            assert!(
                (pixels - threshold).abs() < 0.01,
                "допуск в точках разошёлся с порогом: {pixels}"
            );
        }
    }

    // Проверяем правило выбора среди близких целей: плейхед важнее границы клипа.
    #[test]
    fn playhead_wins_over_a_clip_edge_at_the_same_distance() {
        // Две цели на одном расстоянии от запрошенного времени.
        let targets = [
            SnapTarget {
                kind: SnapKind::ClipEdge,
                at: secs(1.95),
            },
            SnapTarget {
                kind: SnapKind::Playhead,
                at: secs(2.05),
            },
        ];
        // Окно времени: 100 точек на секунду, поэтому восемь точек допуска — восемь сотых секунды.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Запрашиваем время ровно между целями.
        let result = snap_time(view, secs(2.0), &targets, 8.0);
        // Побеждает плейхед: он важнее при равном расстоянии.
        assert_eq!(result.at, secs(2.05));
        assert_eq!(
            result.target.map(|target| target.kind),
            Some(SnapKind::Playhead)
        );
    }

    // Проверяем, что набор без маркеров оставляет только границы клипов и плейхед.
    //
    // Это набор для перетаскивания маркера: его собственное прежнее место целью быть не должно.
    #[test]
    fn marker_drag_targets_skip_markers() {
        // Документ с двумя клипами.
        let (mut project, _first, _second) = project_with_two_clips();
        // Маркер линейки на третьей секунде.
        project
            .add_marker(secs(3.0))
            .expect("маркер теста ставится");
        // Набор без маркеров: притягивают только границы клипов и плейхед.
        let collected = targets_without_markers(&project, secs(7.0), &[]);
        // Маркеров в наборе нет.
        assert!(
            !collected
                .iter()
                .any(|target| target.kind == SnapKind::Marker),
            "маркер попал в цели перетаскивания маркера: {collected:?}"
        );
        // Границы клипов и плейхед остались: правка по-прежнему цепляется за содержимое.
        assert!(
            collected
                .iter()
                .any(|target| target.kind == SnapKind::ClipEdge)
        );
        assert!(
            collected
                .iter()
                .any(|target| target.kind == SnapKind::Playhead)
        );
    }

    // Проверяем, что дальняя цель не притягивает время.
    #[test]
    fn far_targets_leave_the_time_alone() {
        // Единственная цель далеко от запрошенного времени.
        let targets = [SnapTarget {
            kind: SnapKind::Marker,
            at: secs(20.0),
        }];
        // Мелкий масштаб: допуск в восемь точек равен двум секундам времени.
        let view = TimelineView::new(Time::ZERO, 4.0);
        // Запрашиваем время в десяти секундах от цели.
        let result = snap_time(view, secs(10.0), &targets, 8.0);
        // Время не меняется, направляющей линии нет.
        assert_eq!(result.at, secs(10.0));
        assert!(result.target.is_none());
    }

    // Проверяем состав целей: границы клипов, плейхед и маркеры, без двигаемых клипов.
    #[test]
    fn targets_cover_clip_edges_markers_and_the_playhead() {
        // Документ с двумя клипами.
        let (mut project, first, second) = project_with_two_clips();
        // Маркер линейки на третьей секунде.
        project
            .add_marker(secs(3.0))
            .expect("маркер теста ставится");
        // Плейхед стоит на седьмой секунде.
        let playhead = secs(7.0);
        // Свои границы двигаемого клипа не притягивают.
        let collected = targets(&project, playhead, &[first]);
        // Плейхед есть в списке.
        assert!(
            collected
                .iter()
                .any(|target| target.kind == SnapKind::Playhead && target.at == playhead)
        );
        // Маркер есть в списке.
        assert!(
            collected
                .iter()
                .any(|target| target.kind == SnapKind::Marker && target.at == secs(3.0))
        );
        // Границы второго клипа есть в списке.
        assert!(
            collected
                .iter()
                .any(|target| target.at == second_start(&project, second)),
            "границы соседнего клипа обязаны притягивать"
        );
        // Границы двигаемого клипа в список не попали.
        // Клипы стоят встык, поэтому двигаемый проверяем отдельно: без обоих клипов границ нет,
        // остаётся только начало монтажа.
        let without_clips = targets(&project, playhead, &[first, second]);
        let edges: Vec<Time> = without_clips
            .iter()
            .filter(|target| target.kind == SnapKind::ClipEdge)
            .map(|target| target.at)
            .collect();
        assert_eq!(edges, [Time::ZERO]);
    }

    // Отдаём начало клипа документа: тесту нужно его время.
    fn second_start(project: &Project, clip: ClipId) -> Time {
        // Клип существует по построению документа теста.
        project.clip(clip).expect("клип теста есть").start()
    }

    // Проверяем прилипание сдвига клипа: к цели тянется его граница.
    #[test]
    fn snap_shift_pulls_the_clip_edge_to_the_target() {
        // Документ с двумя клипами.
        let (project, _first, second) = project_with_two_clips();
        // Диапазон клипа на момент начала жеста: его начало и есть цель проверки.
        let before = project.clip(second).expect("клип теста есть").timeline();
        // Цель прилипания: начало первого клипа.
        let targets = [SnapTarget {
            kind: SnapKind::ClipEdge,
            at: secs(0.0),
        }];
        // Крупный масштаб: восемь точек допуска — это меньше десятой секунды.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Тянем клип на полсекунды вправо: его начало встаёт на 2.5 секунды.
        let snapped = snap_shift(view, before, secs(0.5), &targets, 8.0);
        // Ближайшая цель далеко, поэтому сдвиг не меняется.
        assert_eq!(snapped.shift, secs(0.5));
        assert!(snapped.target.is_none());
        // Теперь тянем так, чтобы начало клипа встало рядом с целью: 0.05 секунды промаха.
        let snapped = snap_shift(view, before, secs(-1.95), &targets, 8.0);
        // Начало клипа притянулось ровно к цели: сдвиг равен минус двум секундам.
        assert_eq!(snapped.shift, secs(-2.0));
        assert_eq!(snapped.target.map(|target| target.at), Some(secs(0.0)));
    }
}
