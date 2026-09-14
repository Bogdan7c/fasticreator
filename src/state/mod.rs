//! Состояние интерфейса, разбитое по зонам окна, плюс общие утилиты времени.
//! Каждая зона владеет своим состоянием, root UiState только собирает их.
// Импортируем точное время документа.
use crate::model::time::{TICKS_PER_SECOND, Time};
// Импортируем частоту кадров проекта.
use crate::model::settings::FrameRate;

// Подмодуль корневого UI-состояния приложения.
pub mod ui_state;
// Реэкспорт корневого состояния для удобных путей `state::UiState`.
pub use ui_state::UiState;
// Подмодуль состояния библиотеки ассетов.
pub mod library;
// Подмодуль состояния инспектора.
pub mod inspector;
// Подмодуль состояния таймлайна.
pub mod timeline;
// Подмодуль состояния плеера.
pub mod player;
// Подмодуль выделения клипов: набор по идентификаторам и главный клип.
pub mod selection;
// Подмодуль активного жеста таймлайна: стартовые значения перетаскивания и рамка выделения.
pub mod drag;
// Подмодуль работы с маркерами линейки: выбор и перетаскивание.
pub mod marker;

// Переводим время документа в строку ЧЧ:ММ:СС:Кадр с учётом частоты кадров проекта.
pub fn format_timecode(time: Time, frame_rate: FrameRate) -> String {
    // Отрицательное время считаем нулевым.
    let time = if time.is_negative() { Time::ZERO } else { time };
    // Начало текущей секунды в тиках: отбрасываем всё, что меньше секунды.
    let second_start_ticks = (time.ticks() / TICKS_PER_SECOND) * TICKS_PER_SECOND;
    // Целое число секунд с начала документа для час-минутных полей.
    let whole = (time.ticks() / TICKS_PER_SECOND) as u64;
    // Считаем часы делением на 3600.
    let hours = whole / 3600;
    // Считаем минуты из остатка.
    let minutes = (whole % 3600) / 60;
    // Считаем секунды из остатка минуты.
    let secs = whole % 60;
    // Кадры внутри секунды считаем как разницу номеров кадров на границе и внутри неё.
    let frames = frame_rate.frame_index_at(time)
        - frame_rate.frame_index_at(Time::from_ticks(second_start_ticks));
    // Собираем строку с ведущими нулями.
    format!("{:02}:{:02}:{:02}:{:02}", hours, minutes, secs, frames)
}

// Переводим время документа в короткую строку ММ:СС для тесных мест.
pub fn format_timecode_short(time: Time) -> String {
    // Отрицательное время считаем нулевым.
    let time = if time.is_negative() { Time::ZERO } else { time };
    // Целое число секунд с начала документа.
    let whole = (time.ticks() / TICKS_PER_SECOND) as u64;
    // Считаем минуты делением на 60.
    let minutes = whole / 60;
    // Считаем секунды из остатка минуты.
    let secs = whole % 60;
    // Собираем короткую строку с ведущими нулями.
    format!("{:02}:{:02}", minutes, secs)
}

// Переводим время документа в компактную подпись линейки: часы появляются только у длинных проектов.
// Делениям таймлайна нужна короткая строка: ММ:СС у часа проекта и Ч:ММ:СС у многочасового.
pub fn format_timecode_compact(time: Time) -> String {
    // Отрицательное время считаем нулевым: линейка начинается с нуля.
    let time = if time.is_negative() { Time::ZERO } else { time };
    // Целое число секунд с начала документа.
    let whole = (time.ticks() / TICKS_PER_SECOND) as u64;
    // Считаем часы делением на 3600.
    let hours = whole / 3600;
    // Считаем минуты из остатка часа.
    let minutes = (whole % 3600) / 60;
    // Считаем секунды из остатка минуты.
    let secs = whole % 60;
    // У проекта короче часа часы не показываем: подпись остаётся короткой.
    if hours == 0 {
        format!("{minutes:02}:{secs:02}")
    } else {
        // У длинного проекта часы нужны: иначе подписи повторяются каждый час.
        format!("{hours}:{minutes:02}:{secs:02}")
    }
}

// Переводим время документа в подпись с кадрами, но без лишних часов.
//
// Подпись нужна там, где место ограничено: колонка заголовков линейки и кадровые деления.
// У проекта короче часа часы не показываются, у многочасового — показываются обязательно,
// иначе подписи повторялись бы каждый час.
pub fn format_timecode_frames(time: Time, frame_rate: FrameRate) -> String {
    // Отрицательное время считаем нулевым.
    let time = if time.is_negative() { Time::ZERO } else { time };
    // Часы проекта: по ним выбирается длина подписи.
    let hours = (time.ticks() / TICKS_PER_SECOND) as u64 / 3600;
    // Короткий проект показывает минуты, секунды и кадры: полный формат не влезал бы в колонку.
    if hours == 0 {
        // Полный таймкод без часов: минуты, секунды и кадр.
        let full = format_timecode(time, frame_rate);
        // Отбрасываем ведущие «00:» часов.
        full.strip_prefix("00:").map(str::to_string).unwrap_or(full)
    } else {
        // У длинного проекта часы нужны: иначе время плейхеда не отличить от начала проекта.
        format_timecode(time, frame_rate)
    }
}

// Тесты утилит времени.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    use super::{format_timecode, format_timecode_short};
    use crate::model::settings::FrameRate;
    use crate::model::time::Time;
    // Проверяем полный формат строки времени на границе и внутри кадра.
    #[test]
    // Тест строки времени.
    fn timecode_formats() {
        // Частота 30 кадров в секунду.
        let frame_rate = FrameRate::whole(30).unwrap();
        // Форматируем ровно четыре секунды.
        let row = format_timecode(Time::try_from_secs_f64(4.0).unwrap(), frame_rate);
        // Утверждаем точный формат без кадров.
        assert_eq!(row, "00:00:04:00");
        // Форматируем половину секунды при 30 fps: ровно 15 кадров внутри секунды.
        let row = format_timecode(Time::try_from_secs_f64(4.5).unwrap(), frame_rate);
        // Утверждаем кадр внутри четвёртой секунды, а не сдвинутую секунду.
        assert_eq!(row, "00:00:04:15");
        // Частота 25 кадров в секунду.
        let frame_rate = FrameRate::whole(25).unwrap();
        // Форматируем 4.5 секунды при 25 fps.
        let row = format_timecode(Time::try_from_secs_f64(4.5).unwrap(), frame_rate);
        // Утверждаем, что кадры считаются по частоте проекта, а не по зашитому 30 fps.
        assert_ne!(row, "00:00:04:00");
        // Утверждаем двенадцатый кадр при 25 fps.
        assert_eq!(row, "00:00:04:12");
        // Форматируем отрицательное время.
        let row = format_timecode(Time::try_from_secs_f64(-2.0).unwrap(), frame_rate);
        // Утверждаем, что отрицательное время показывается как ноль.
        assert_eq!(row, "00:00:00:00");
    }
    // Проверяем короткий формат строки времени.
    #[test]
    // Тест короткой строки для тесных мест.
    fn short_timecode_formats() {
        // Форматируем 65 секунд.
        let row = format_timecode_short(Time::try_from_secs_f64(65.0).unwrap());
        // Утверждаем формат минуты и секунды.
        assert_eq!(row, "01:05");
        // Форматируем отрицательное время.
        let row = format_timecode_short(Time::try_from_secs_f64(-1.0).unwrap());
        // Утверждаем, что отрицательное время показывается как ноль.
        assert_eq!(row, "00:00");
        // Компактная подпись у проекта короче часа остаётся минутной.
        let row = crate::state::format_timecode_compact(Time::try_from_secs_f64(65.0).unwrap());
        assert_eq!(row, "01:05");
        // Подпись колонки заголовков у проекта короче часа не несёт часов: колонка узкая.
        let row = crate::state::format_timecode_frames(
            Time::try_from_secs_f64(4.5).unwrap(),
            FrameRate::whole(30).unwrap(),
        );
        assert_eq!(row, "00:04:15");
        // У многочасового проекта часы остаются: иначе время не отличить от начала проекта.
        let row = crate::state::format_timecode_frames(
            Time::try_from_secs_f64(3725.5).unwrap(),
            FrameRate::whole(30).unwrap(),
        );
        assert_eq!(row, "01:02:05:15");
        // У многочасового проекта появляются часы: иначе подписи повторялись бы каждый час.
        let row = crate::state::format_timecode_compact(Time::try_from_secs_f64(3725.0).unwrap());
        assert_eq!(row, "1:02:05");
    }
}
