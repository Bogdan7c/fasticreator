//! Состояние интерфейса, разбитое по зонам окна, плюс общие утилиты времени.
//! Каждая зона владеет своим состоянием, root UiState только собирает их.
// Импортируем точное время документа.
use crate::model::time::{TICKS_PER_SECOND, Time};
use typed_number::is_decimal_mark;
// Импортируем частоту кадров проекта.
use crate::model::settings::FrameRate;

// Подмодуль корневого UI-состояния приложения.
pub mod connections;
pub mod in_sight;
pub mod journal;
pub mod key_desk;
pub mod last_choice;
pub mod motion_sound;
pub mod note_desk;
pub mod notice_offer;
pub mod recording;
pub mod row_maker;
/// Набор чисел: какие знаки считаются десятичной точкой.
pub(crate) mod typed_number;
pub mod ui_state;
// Реэкспорт корневого состояния для удобных путей `state::UiState`.
pub use ui_state::UiState;
/// Пояснения к эффектам.
pub mod effect_choice;
pub mod effect_note;
pub mod effect_source;
pub mod effect_tile;
// Подмодуль состояния библиотеки ассетов.
pub mod library;
// Подмодуль состояния таймлайна.
pub mod time_selection;
pub mod timeline;
// Подмодуль состояния плеера.
pub mod levels;
pub mod player;
/// На что указывают человеку чужие программы.
pub mod pointing;
// Подмодуль editor-overlay: режим crop и абсолютные стартовые значения canvas-жеста.
pub mod canvas;
/// Цвет под указателем, каким его видит инструмент.
pub mod color_eye;
/// Рука, которая правит цвет прямо на кадре.
pub mod color_hand;
/// Сравнение кадра с образцом.
pub mod compare;
pub mod draw_tool;
/// Какую маску правят и какой контур рисуют.
pub mod mask_tool;
/// Проверка по исходникам.
pub mod object_fix;
pub mod object_search;
pub mod originals;
pub mod outline_pull;
pub mod particle_desk;
pub mod physics_desk;
pub mod pin_tool;
/// Лёгкие копии: сколько готово и облегчён ли кадр.
pub mod proxies;
/// Что готово впрок.
pub mod ready_strip;
pub mod ripple_hold;
pub mod surface_search;
/// Выделенные буквы титра и набор прямо в просмотре.
pub mod title_tool;
pub mod track_tool;
pub mod works;
pub mod zone_desk;
// Подмодуль выделения клипов: набор по идентификаторам и главный клип.
/// Куда смотрит окно: место в документе и дорога к нему.
pub mod client_view;
pub mod scopes;
pub mod selection;
pub mod sequence;
// Подмодуль активного жеста таймлайна: стартовые значения перетаскивания и рамка выделения.
pub mod aim;
pub mod drag;
pub mod enhance;
pub mod kept_physics;
pub mod prepared;
pub mod settings_window;
pub mod sound_drag;
/// Выделенные слова речи.
pub mod speech_selection;
pub mod speed_line;
pub mod steadiness;
pub mod table_view;
pub mod transcript;
/// Ветки проекта: меню и панель «Take changes».
pub mod variants;
pub mod voice;
// Подмодуль работы с маркерами линейки: выбор и перетаскивание.
pub mod marker;

// Причина, по которой строку таймкода нельзя превратить в позицию плейхеда.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Различаем форму строки, число, диапазон поля и переполнение времени.
pub enum TimecodeParseError {
    // Строка не содержит ровно четыре поля `HH:MM:SS:FF`.
    InvalidShape,
    // Одно из полей не является неотрицательным целым числом.
    InvalidNumber,
    // Минуты, секунды или номер кадра не помещаются в свою единицу времени.
    ValueOutOfRange,
    // Получившееся время не помещается в точные тики документа.
    TimeOutOfRange,
}

// Переводим времени документа в non-drop timecode ЧЧ:ММ:СС:Кадр с учётом частоты проекта.
// Дробная частота использует номинальную шкалу кадров: 30000/1001 кодируется как 30 NDF.
pub fn format_timecode(time: Time, frame_rate: FrameRate) -> String {
    // Отрицательное время считаем нулевым.
    let time = if time.is_negative() { Time::ZERO } else { time };
    // Находим номер начавшегося кадра, а не приближённое число секунд.
    let frame_index = frame_rate.frame_index_at(time);
    // Получаем номинальное число кадров в секунде для стабильного non-drop timecode.
    let nominal_fps = timecode_nominal_fps(frame_rate);
    // Считаем число timecode-секунд по номеру кадра.
    let whole_seconds = frame_index / nominal_fps;
    // Считаем часы делением на 3600.
    let hours = whole_seconds / 3_600;
    // Считаем минуты из остатка.
    let minutes = (whole_seconds % 3_600) / 60;
    // Считаем секунды из остатка минуты.
    let secs = whole_seconds % 60;
    // Кадр внутри секунды — остаток от номинальной шкалы.
    let frames = frame_index % nominal_fps;
    // Собираем строку с ведущими нулями.
    format!("{hours:02}:{minutes:02}:{secs:02}:{frames:02}")
}

/// Разбирает non-drop timecode в точное начало кадра проекта.
///
/// Поля считаются справа: кадры, секунды, минуты, часы; старшие можно не писать. Без
/// разделителей цифры делятся по две: `515` — это 5 секунд 15 кадров. Старшее из написанных
/// полей не ограничено, поэтому `90` — девяносто кадров.
pub fn parse_timecode(input: &str, frame_rate: FrameRate) -> Result<Time, TimecodeParseError> {
    let [frames, seconds, minutes, hours] = timecode_fields(input.trim())?;
    let nominal_fps = timecode_nominal_fps(frame_rate);
    let limits = [(frames, nominal_fps), (seconds, 60), (minutes, 60)];
    let above = [
        [seconds, minutes, hours],
        [minutes, hours, None],
        [hours, None, None],
    ];
    for ((value, limit), above) in limits.into_iter().zip(above) {
        let is_leading = above.iter().all(Option::is_none);
        if !is_leading && value.unwrap_or(0) >= limit {
            return Err(TimecodeParseError::ValueOutOfRange);
        }
    }
    let [frames, seconds, minutes, hours] =
        [frames, seconds, minutes, hours].map(|field| field.unwrap_or(0));
    let minutes = minutes
        .checked_mul(60)
        .ok_or(TimecodeParseError::TimeOutOfRange)?;
    // Считаем число timecode-секунд с проверкой переполнения.
    let whole_seconds = hours
        .checked_mul(3_600)
        .and_then(|value| value.checked_add(minutes))
        .and_then(|value| value.checked_add(seconds))
        .ok_or(TimecodeParseError::TimeOutOfRange)?;
    // Переводим позицию NDF в глобальный номер кадра без промежуточных float.
    let frame_index = whole_seconds
        .checked_mul(nominal_fps)
        .and_then(|value| value.checked_add(frames))
        .ok_or(TimecodeParseError::TimeOutOfRange)?;
    // Кадр начинается на точной длительности одного кадра, умноженной на его номер.
    let frame_ticks = i128::from(frame_rate.frame_duration().ticks()) * i128::from(frame_index);
    // Возвращаем проверенное время начала кадра.
    Ok(Time::from_ticks(
        i64::try_from(frame_ticks).map_err(|_| TimecodeParseError::TimeOutOfRange)?,
    ))
}

// Находим номинальное число кадров в секунде для non-drop timecode.
fn timecode_nominal_fps(frame_rate: FrameRate) -> u64 {
    // Берём точную дробь FPS проекта.
    let ratio = frame_rate.ratio();
    // Округляем частоту вверх: 30000/1001 становится 30, целая 25 остаётся 25.
    ratio.numerator().div_ceil(ratio.denominator())
}

/// Написанные поля справа налево: кадры, секунды, минуты, часы. `None` — поле не написано.
fn timecode_fields(input: &str) -> Result<[Option<u64>; 4], TimecodeParseError> {
    // Точка таймкода — тоже разделитель, какой бы знак ни дала её клавиша.
    let is_separator = |symbol: char| matches!(symbol, ':' | ';') || is_decimal_mark(symbol);
    if !input.chars().any(|symbol| symbol.is_ascii_digit()) {
        return Err(TimecodeParseError::InvalidShape);
    }
    let written: Vec<&str> = if input.contains(is_separator) {
        input.rsplit(is_separator).collect()
    } else if input.is_ascii() {
        input.as_bytes().rchunks(2).map(ascii_text).collect()
    } else {
        return Err(TimecodeParseError::InvalidNumber);
    };
    if written.len() > 4 {
        return Err(TimecodeParseError::InvalidShape);
    }
    let mut fields = [None; 4];
    for (field, text) in fields.iter_mut().zip(written) {
        // «5:» — это пять секунд ровно: пустое поле считается нулём.
        let is_number = text.bytes().all(|symbol| symbol.is_ascii_digit());
        let value = if text.is_empty() { Ok(0) } else { text.parse() };
        *field = match value {
            Ok(value) if is_number => Some(value),
            _ => return Err(TimecodeParseError::InvalidNumber),
        };
    }
    Ok(fields)
}

/// Кусок строки, про которую уже известно, что она ASCII.
fn ascii_text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap_or_default()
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
    use super::{TimecodeParseError, format_timecode, format_timecode_short, parse_timecode};
    use crate::model::time::Time;
    // Импортируем частоту кадров для проверок форматирования и разбора.
    use crate::model::settings::FrameRate;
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

    // Проверяем разбор таймкода с точностью одного кадра проекта.
    #[test]
    // Тест ввода таймкода на частоте, выбранной проектом.
    fn timecode_parses_exact_project_frame() {
        // Берём 25 fps: один кадр обязан быть ровно одной двадцать пятой секунды.
        let frame_rate = FrameRate::whole(25).unwrap();
        // Разбираем первый кадр после нуля.
        let at = parse_timecode("00:00:00:01", frame_rate).unwrap();
        // Утверждаем точную длительность кадра, а не приблизительные секунды.
        assert_eq!(at, frame_rate.frame_duration());
        // Разбираем кадр в следующей секунде и проверяем обратимый формат.
        let at = parse_timecode("00:00:01:00", frame_rate).unwrap();
        // Строка соответствует позиции, которую отдаёт форматтер.
        assert_eq!(format_timecode(at, frame_rate), "00:00:01:00");
        // Двадцать пятый кадр в секунде уже не существует.
        assert_eq!(
            parse_timecode("00:00:00:25", frame_rate),
            Err(TimecodeParseError::ValueOutOfRange)
        );
    }

    #[test]
    fn timecode_accepts_the_decimal_key_of_a_russian_layout() {
        let rate = FrameRate::whole(25).unwrap();
        assert_eq!(
            parse_timecode("5ю10", rate),
            parse_timecode("00:00:05:10", rate)
        );
    }

    // Проверяем round-trip дробной частоты на границах секунд и минут NDF-шкалы.
    #[test]
    // Тест стандартной номинальной шкалы для 30000/1001.
    fn fractional_timecode_round_trips_as_non_drop() {
        // Берём точную вещательную частоту, не приближая её float-значением 29.97.
        let frame_rate = FrameRate::new(30_000, 1_001).unwrap();
        // Кадр 29 заканчивает нулевую NDF-секунду.
        let final_frame = Time::from_ticks(frame_rate.frame_duration().ticks() * 29);
        // Форматируем границу без потери кадра.
        assert_eq!(format_timecode(final_frame, frame_rate), "00:00:00:29");
        // Строка точно возвращает ту же границу.
        assert_eq!(parse_timecode("00:00:00:29", frame_rate), Ok(final_frame));
        // Первый кадр следующей NDF-секунды имеет номер 30.
        let next_second = Time::from_ticks(frame_rate.frame_duration().ticks() * 30);
        // Формат не опирается на фактическую секунду модели, поэтому остаётся обратимым.
        assert_eq!(format_timecode(next_second, frame_rate), "00:00:01:00");
        // Ввод снова даёт тот же точный кадр.
        assert_eq!(parse_timecode("00:00:01:00", frame_rate), Ok(next_second));
        // Проверяем границу минуты на том же контракте.
        let minute = Time::from_ticks(frame_rate.frame_duration().ticks() * 1_800);
        // Номинальные 30 fps дают ровно 1 800 кадров в NDF-минуте.
        assert_eq!(format_timecode(minute, frame_rate), "00:01:00:00");
        // И эта граница разбирается обратно в тот же кадр.
        assert_eq!(parse_timecode("00:01:00:00", frame_rate), Ok(minute));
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
