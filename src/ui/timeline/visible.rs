//! Видимая часть дорожки: какие клипы попадают в кадр и где стоят их плашки.
//!
//! Здесь живёт вся арифметика клипов, которая ничего не рисует и не принимает ввод:
//! перевод времени в координаты, отбор клипов по видимой части времени и свободное место
//! у плашки под зону клика. Поэтому правила проверяются тестами без окна.
//!
//! Ключевое обещание шага 20 — стоимость кадра следует за **видимой частью**, а не за размером
//! проекта. Клипы дорожки отсортированы по началу (это правило держит `Track::insert_clip`),
//! но их концы могут идти в произвольном порядке. Дорожка владеет индексом максимальных
//! концов интервалов: он пропускает невидимые группы даже при длинном клипе поверх них.

// Импортируем прямоугольник и границы: в них выражается видимая часть и место плашки.
use eframe::egui::{Rangef, Rect};

// Импортируем устойчивый идентификатор клипа: им адресуется клип активного жеста.
use crate::model::ids::ClipId;
// Импортируем клип: из него берётся время начала и конца.
use crate::model::project::{Clip, Track};
// Импортируем области кадра панели.
use crate::timeline::layout::TimelineFrame;
// Импортируем видимое окно времени.
use crate::timeline::view::TimelineView;

// Запас к видимой области времени при отборе видимых клипов: плашка, начавшаяся ровно
// на кромке, ещё видна, и терять её нельзя.
const VISIBLE_SLACK_PX: f32 = 1.0;

// Отдаём номера клипов видимой части и, отдельно, клипа активного жеста.
pub(crate) fn visible_clips(
    // Дорожка владеет и клипами, и индексом их интервалов.
    track: &Track,
    frame: TimelineFrame,
    view: TimelineView,
    area: Rect,
    dragged: Option<ClipId>,
) -> Vec<usize> {
    let first_time = frame.time_at_screen_x(view, area.min.x - VISIBLE_SLACK_PX);
    let last_time = frame.time_at_screen_x(view, area.max.x + VISIBLE_SLACK_PX);
    let mut indices: Vec<usize> = track
        .clip_indices_in_window(first_time, last_time)
        .collect();
    // Клип жеста обслуживается и за краем окна. Добавляем только его: расширение
    // сплошного диапазона захватило бы все невидимые клипы между ним и окном.
    if let Some(dragged) = dragged
        && let Some(index) = track.clips().iter().position(|clip| clip.id() == dragged)
        && let Err(position) = indices.binary_search(&index)
    {
        indices.insert(position, index);
    }
    indices
}

// Считаем координаты плашки клипа в экранных координатах.
pub(crate) fn visual_range(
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
pub(crate) fn free_space_before(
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
pub(crate) fn free_space_after(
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

// Тесты видимой части: окно зависит от времени под кромками области, а не от числа клипов.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля видимой части.
    use super::*;
    // Импортируем конфиг панели: из него берётся постоянная геометрия.
    use crate::config::AppConfig;
    // Импортируем точку и вектор: ими задаётся панель теста.
    use eframe::egui::{Pos2, Vec2};
    // Импортируем вид материала: клип берёт материал из источника.
    use crate::model::media::MediaKind;
    // Импортируем документ и описание клипа: список клипов собирается владельцем документа.
    use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
    // Импортируем настройки проекта.
    use crate::model::settings::ProjectSettings;
    // Импортируем точное время, интервалы и устойчивый номер дорожки.
    use crate::model::ids::TrackId;
    use crate::model::time::{Time, TimeRange};
    // Импортируем постоянную геометрию панели и её владельца областей кадра.
    use crate::timeline::layout::{TimelineFrame, TimelineLayout};

    // Секунды теста в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Дорожка теста: `count` клипов подряд по `clip_secs` секунд каждый.
    fn sequential_track(
        // Документ, в который добавляется дорожка.
        project: &mut Project,
        // Сколько клипов положить на дорожку.
        count: usize,
        // Длительность одного клипа в секундах.
        clip_secs: f64,
    ) -> TrackId {
        // Дорожка несёт клипы подряд.
        let track = project.add_track(TrackKind::Video, "V1");
        // Источник один на все клипы: повторный клип создаёт новый ClipId, а не новый файл.
        let source = project
            .add_media_source("cut.mp4", MediaKind::Video, secs(clip_secs))
            .expect("источник теста добавляется");
        // Раскладываем клипы вплотную.
        for index in 0..count {
            // Начало клипа считается номером, умноженным на длительность.
            let start = index as f64 * clip_secs;
            // Описание клипа: материал берётся с начала источника.
            let spec = ClipSpec::media(
                // Имя клипа нумеруется по порядку.
                format!("Cut {index}").as_str(),
                // Ссылка на общий источник.
                source,
                // Диапазон клипа на таймлайне.
                TimeRange::new(secs(start), secs(start + clip_secs)).expect("интервал верен"),
                // Точка входа в материал.
                Time::ZERO,
                // Обычная скорость.
                Speed::NORMAL,
            );
            // Клип ставится настоящей командой документа.
            project
                .add_clip(track, spec)
                .expect("клип теста добавляется");
        }
        // Отдаём номер дорожки.
        track
    }

    // Области кадра теста: панель 1360×268, область дорожек без тулбара.
    fn frame(config: &AppConfig) -> TimelineFrame {
        // Геометрия панели берётся из конфига приложения.
        let layout = TimelineLayout::from_config(config);
        // Тело панели — её высота без тулбара и полосы прокрутки.
        let tracks = Rect::from_min_size(
            Pos2::new(0.0, layout.ruler_height),
            Vec2::new(
                1360.0,
                268.0 - config.layout.timeline_toolbar_height - layout.ruler_height,
            ),
        );
        // Собираем геометрию кадра.
        TimelineFrame::new(layout, tracks)
    }

    // Проверяем, что видимое окно отбирает только клипы под кромками вида.
    #[test]
    fn window_keeps_clips_under_the_viewport_edges() {
        // Документ из сотни клипов по полсекунды.
        let mut project = Project::new(ProjectSettings::default());
        // Клипы лежат на одной дорожке.
        let track = sequential_track(&mut project, 100, 0.5);
        // Клипы дорожки в порядке времени.
        let track = project.track(track).expect("дорожка теста существует");
        let clips = track.clips();
        // Конфиг приложения и области кадра.
        let config = AppConfig::default();
        let frame = frame(&config);
        // Область времени панели.
        let area = frame.clips();
        // Сотня пикселей в секунду: ширина вида покрывает лишь малую часть проекта.
        let view = TimelineView::new(Time::ZERO, 100.0);
        let window = visible_clips(track, frame, view, area, None);
        // В окно попадают только клипы видимой части времени, а не все сто.
        let visible_secs = area.width() / 100.0;
        let expected = (visible_secs / 0.5).ceil() as usize;
        assert!(
            window.len() >= expected && window.len() <= expected + 2,
            "окно {window:?} не совпало с видимой частью времени"
        );
        // Клипы за правой кромкой в окно не попадают.
        assert!(
            window.last().copied().unwrap_or(0) < clips.len() - 1,
            "окно захватило весь документ"
        );
        // Первый клип виден: окно начинается с него.
        assert_eq!(window.first(), Some(&0));
    }

    // Проверяем, что окно не зависит от размера документа: тысяча клипов даёт то же окно.
    #[test]
    fn window_is_independent_of_document_size() {
        // Два документа: короткий и длинный, с одинаковым началом.
        let mut small = Project::new(ProjectSettings::default());
        let small_track = sequential_track(&mut small, 100, 0.5);
        // Конфиг и области кадра одни на оба документа.
        let config = AppConfig::default();
        let frame = frame(&config);
        let area = frame.clips();
        // Сотня пикселей в секунду: видимая часть времени много короче обоих документов.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Видимое окно короткого документа.
        let small_window = visible_clips(
            small.track(small_track).expect("дорожка существует"),
            frame,
            view,
            area,
            None,
        );
        // Длинный документ: тысяча клипов по полсекунды.
        let mut large = Project::new(ProjectSettings::default());
        let large_track = sequential_track(&mut large, 1_000, 0.5);
        // Видимое окно длинного документа.
        let large_window = visible_clips(
            large.track(large_track).expect("дорожка существует"),
            frame,
            view,
            area,
            None,
        );
        // Окно длинного документа ограничено видимой частью времени, а не числом клипов.
        assert_eq!(small_window, large_window);
        // Из тысячи клипов в кадр попали единицы: окно ограничено видимой частью времени.
        assert!(large_window.len() < 100, "окно выросло вместе с документом");
    }

    // Проверяем, что клип активного жеста остаётся в окне, даже уехав за край вида.
    #[test]
    fn dragged_clip_stays_in_the_window_out_of_view() {
        // Документ из сотни клипов по полсекунды.
        let mut project = Project::new(ProjectSettings::default());
        let track = sequential_track(&mut project, 100, 0.5);
        // Клипы дорожки.
        let track = project.track(track).expect("дорожка теста существует");
        let clips = track.clips();
        // Идентификатор далёкого клипа: он уехал далеко за правую кромку вида.
        let far = clips[90].id();
        // Конфиг и области кадра.
        let config = AppConfig::default();
        let frame = frame(&config);
        let area = frame.clips();
        // Вид на начало проекта: далёкий клип за правой кромкой.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Без жеста окно его не содержит.
        let plain = visible_clips(track, frame, view, area, None);
        assert!(!plain.contains(&90));
        // С активным жестом клип обязан попасть в окно: иначе он перестал бы следовать за курсором.
        let dragged = visible_clips(track, frame, view, area, Some(far));
        assert!(dragged.contains(&90), "клип жеста потерялся из окна");
        assert_eq!(
            dragged.len(),
            plain.len() + 1,
            "жест захватил невидимые промежуточные клипы"
        );
        // Видимые клипы никуда не пропали.
        assert!(dragged.contains(&0));
    }

    // Проверяем, что пустая дорожка и пустой вид не дают ни одного клипа.
    #[test]
    fn empty_windows_are_empty() {
        // Конфиг и области кадра.
        let config = AppConfig::default();
        let frame = frame(&config);
        let area = frame.clips();
        // Вид на начало проекта при обычном масштабе.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Пустой список клипов.
        let mut project = Project::new(ProjectSettings::default());
        let track = project.add_track(TrackKind::Video, "Empty");
        assert!(visible_clips(project.track(track).unwrap(), frame, view, area, None).is_empty());
    }
}
