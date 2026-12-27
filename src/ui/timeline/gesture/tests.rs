//! Тесты машины жеста: перескок на свободную дорожку, наложение оверлея и отказы обрезки.
//!
//! Тесты работают без окна: план размещения и план обрезки читают документ, поэтому правило
//! «сосед не сдвигается» проверяется прямо на модели.

// Импортируем всё из модуля жеста: тесты проверяют его правила.
use super::*;
use crate::test_support::DirectEdits;
// Импортируем устойчивый идентификатор дорожки: тестовый документ адресует дорожки значениями.
use crate::model::ids::TrackId;
// Импортируем вид материала: тестовый документ добавляет источники.
use crate::model::media::MediaKind;
// Импортируем план размещения и описание клипа: тесты проверяют план по документу.
use crate::model::project::{ClipEdge, ClipSpec, PlannedClip, ShiftPlan, Speed, TrackKind};
// Импортируем настройки проекта: документ открывается с настройками по умолчанию.
use crate::model::settings::ProjectSettings;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::TimeRange;

// Считаем время в секундах тем же способом, что и документ.
fn secs(value: f64) -> Time {
    // Ошибка перевода означает ошибку теста.
    Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
}

// Документ с двумя видеодорожками и одним клипом на главной.
fn project_with_two_video_tracks() -> (Project, TrackId, TrackId, ClipId) {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя дорожка будет оверлеем.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Нижняя дорожка — главная: на ней клипы не накладываются.
    let main = project.add_track(TrackKind::Video, "V2");
    // Источник длится столько, сколько занимает клип.
    let source = project
        .add_media_source("Shot", MediaKind::Video, secs(5.0))
        .expect("источник теста добавляется");
    // Описание клипа: материал берётся с начала источника.
    let spec = ClipSpec::media(
        "Shot",
        source,
        TimeRange::new(secs(0.0), secs(2.0)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Клип встаёт на главную дорожку.
    let clip = project.add_clip(main, spec).expect("клип добавляется");
    // Возвращаем документ вместе с дорожками и клипом.
    (project, overlay, main, clip)
}

// Проверяем, что перетаскивание на занятое место главной дорожки находит свободную.
#[test]
fn overlap_on_the_main_track_moves_the_clip_to_a_free_track() {
    // Документ с двумя видеодорожками.
    let (mut project, overlay, main, clip) = project_with_two_video_tracks();
    // Второй клип занимает то же время на главной дорожке.
    let source = project
        .add_media_source("Second", MediaKind::Video, secs(5.0))
        .expect("источник теста добавляется");
    // Описание второго клипа совпадает по времени с первым.
    let spec = ClipSpec::media(
        "Second",
        source,
        TimeRange::new(secs(0.0), secs(2.0)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Второй клип встаёт на главную дорожку поверх первого по времени.
    let blocker = project.add_clip(main, spec).expect("клип добавляется");
    // Переезд первого клипа на занятое место главной дорожки.
    let plan = project.plan_shift(
        &[PlannedClip {
            // Переезжает первый клип.
            clip,
            // Он лежит на главной дорожке: вторая по счёту.
            track_index: 1,
            // Новое время совпадает с занятым местом.
            start: secs(0.5),
            duration: Time::ZERO,
        }],
        clip,
        // Сдвиг времени внутри плана не нужен: он уже учтён в начале.
        Time::ZERO,
        // Пользователь ведёт клип по той же дорожке.
        0,
        crate::model::project::OccupiedSpot::GoesAside,
    );
    // Место занято, но выше есть свободная дорожка: клип перескакивает на неё.
    let placed = match plan {
        // Разбираем готовые места.
        ShiftPlan::Placed(placed) => placed,
        // Другой итог означает, что перескок не работает.
        other => panic!("ожидался перескок на свободную дорожку, получено {other:?}"),
    };
    // Клип встаёт на верхнюю дорожку — оверлей.
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].track, overlay);
    assert_eq!(placed[0].start, secs(0.5));
    // Мешающий клип остался на месте: документ его не сдвигал.
    assert!(project.clip(blocker).is_some());
}

// Проверяем, что на оверлейной дорожке наложение разрешено.
#[test]
fn overlap_is_allowed_on_overlay_tracks() {
    // Документ с двумя видеодорожками.
    let (mut project, overlay, _main, clip) = project_with_two_video_tracks();
    // Второй клип занимает то же время на верхней дорожке.
    let source = project
        .add_media_source("Second", MediaKind::Video, secs(5.0))
        .expect("источник теста добавляется");
    // Описание второго клипа совпадает по времени с первым.
    let spec = ClipSpec::media(
        "Second",
        source,
        TimeRange::new(secs(0.0), secs(2.0)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Второй клип встаёт на верхнюю дорожку — оверлей.
    project.add_clip(overlay, spec).expect("клип добавляется");
    // Переезд первого клипа на оверлей поверх соседа.
    let plan = project.plan_shift(
        &[PlannedClip {
            // Переезжает первый клип.
            clip,
            // Он лежит на главной дорожке.
            track_index: 1,
            // Время совпадает с занятым местом.
            start: secs(0.5),
            duration: Time::ZERO,
        }],
        clip,
        // Сдвиг времени уже учтён.
        Time::ZERO,
        // Пользователь ведёт клип на дорожку выше.
        -1,
        crate::model::project::OccupiedSpot::GoesAside,
    );
    // Наложение на оверлее — не конфликт: клипы слоями лежат друг на друге.
    let placed = match plan {
        // Разбираем готовые места.
        ShiftPlan::Placed(placed) => placed,
        // Другой итог означает, что наложение запретили зря.
        other => panic!("ожидалось наложение на оверлее, получено {other:?}"),
    };
    assert_eq!(placed[0].track, overlay);
}

// Проверяем, что обрезка наружу в соседа блокируется, а внутрь — проходит.
#[test]
fn trim_into_a_neighbour_is_blocked() {
    // Документ с двумя видеодорожками.
    let (mut project, _overlay, main, clip) = project_with_two_video_tracks();
    // Второй клип стоит вплотную справа от первого.
    let source = project
        .add_media_source("Second", MediaKind::Video, secs(5.0))
        .expect("источник теста добавляется");
    // Описание второго клипа: сразу после первого.
    let spec = ClipSpec::media(
        "Second",
        source,
        TimeRange::new(secs(2.0), secs(4.0)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Второй клип встаёт на главную дорожку.
    project.add_clip(main, spec).expect("клип добавляется");
    // Растянуть правый край первого клипа в соседа нельзя.
    let blocked = project.plan_trim(clip, ClipEdge::End, secs(3.0), &[]);
    assert!(matches!(
        blocked,
        crate::model::project::Placement::Blocked { .. }
    ));
    // Сжатие внутрь места не требует.
    let free = project.plan_trim(clip, ClipEdge::End, secs(1.0), &[]);
    assert!(free.is_free());
}

// Проверяем, что новый переход края за пределы материала даёт отказ модели.
#[test]
fn trim_past_the_source_is_refused() {
    // Документ с двумя видеодорожками: источник клипа длится пять секунд.
    let (project, _overlay, _main, clip) = project_with_two_video_tracks();
    // Правый край первого клипа тянется за конец материала: шесть секунд больше пяти.
    let refused = project.plan_trim(clip, ClipEdge::End, secs(6.0), &[]);
    // Модель отказывает той же причиной, что и команда.
    assert_eq!(
        refused,
        crate::model::project::Placement::Refused(ClipOpError::SourceRangeExceedsMedia)
    );
    // Внутри материала край двигается свободно: четыре секунды меньше пяти.
    assert!(
        project
            .plan_trim(clip, ClipEdge::End, secs(4.0), &[])
            .is_free()
    );
}
