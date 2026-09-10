//! Настройки проекта: размер кадра, точная частота кадров и параметры звука.
//! Это данные документа, а не оформления окна: они попадут в файл проекта.

// Импортируем причину отказа модели: настройки тоже валидируются.
use crate::model::error::ModelError;
// Импортируем точную дробь для частоты кадров.
use crate::model::rational::{Rational, greatest_common_divisor};
// Импортируем точное время: длительность кадра и размер тика.
use crate::model::time::{TICKS_PER_SECOND, Time};

// Размер кадра проекта в пикселях.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameSize {
    // Ширина кадра в пикселях.
    width: u32,
    // Высота кадра в пикселях.
    height: u32,
}

// Реализация создания и чтения размера кадра.
impl FrameSize {
    // Создаём размер кадра с проверкой, что он не вырожденный.
    pub fn new(width: u32, height: u32) -> Result<Self, ModelError> {
        // Кадр нулевой ширины или высоты не существует.
        if width == 0 || height == 0 {
            return Err(ModelError::ZeroFrameSize);
        }
        // Собираем проверенный размер.
        Ok(Self { width, height })
    }

    // Отдаём ширину кадра.
    pub const fn width(self) -> u32 {
        // Возвращаем сохранённую ширину.
        self.width
    }

    // Отдаём высоту кадра.
    pub const fn height(self) -> u32 {
        // Возвращаем сохранённую высоту.
        self.height
    }

    // Считаем соотношение сторон для геометрии превью.
    pub fn aspect_ratio(self) -> f32 {
        // Делим ширину на высоту: результат нужен только для пикселей экрана.
        self.width as f32 / self.height as f32
    }

    // Готовим подпись размера для статусной строки.
    pub fn label(self) -> String {
        // Показываем ширину и высоту через знак умножения.
        format!("{}×{}", self.width, self.height)
    }

    // Готовим человеческую подпись соотношения сторон: "16:9" или "9:16".
    // Превью показывает её вместо прежней константы: соотношение берётся из кадра проекта.
    pub fn aspect_label(self) -> String {
        // Сокращаем ширину и высоту на их общий делитель.
        let divisor = greatest_common_divisor(u64::from(self.width), u64::from(self.height));
        // Собираем подпись из сокращённых частей.
        format!(
            "{}:{}",
            // Ширина в сокращённом виде.
            u64::from(self.width) / divisor,
            // Высота в сокращённом виде.
            u64::from(self.height) / divisor
        )
    }
}

// Частота кадров проекта как точная дробь: 30000/1001 не округляется до 29.97.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameRate {
    // Частота кадров в секунду как дробь.
    fps: Rational,
}

// Реализация создания и чтения частоты кадров.
impl FrameRate {
    // Создаём частоту кадров из пары чисел.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, ModelError> {
        // Нулевой числитель или знаменатель не задают частоту.
        let fps = Rational::new(u64::from(numerator), u64::from(denominator))
            .filter(|fps| !fps.is_zero())
            .ok_or(ModelError::ZeroFrameRate)?;
        // Собираем проверенную частоту кадров.
        Ok(Self { fps })
    }

    // Создаём целую частоту кадров: 24, 25, 30, 50 или 60 кадров в секунду.
    pub fn whole(frames_per_second: u32) -> Result<Self, ModelError> {
        // Целая частота задаётся знаменателем один.
        Self::new(frames_per_second, 1)
    }

    // Отдаём частоту кадров точной дробью.
    // Файл проекта хранит именно числитель и знаменатель: 29.97 не превращается в приближение.
    pub const fn ratio(self) -> Rational {
        // Возвращаем дробь, по которой частота была построена.
        self.fps
    }

    // Считаем длительность одного кадра.
    pub fn frame_duration(self) -> Time {
        // Переворачиваем частоту и умножаем секунду на полученную дробь.
        let frame = self
            .fps
            .reciprocal()
            // Нулевая частота отклонена при создании, поэтому обратная дробь существует.
            .unwrap_or(Rational::whole(1));
        // Переводим результат в точное время: для типовых частот он целый по построению.
        Time::from_ticks(TICKS_PER_SECOND).multiplied_saturating(frame)
    }

    // Определяем номер кадра, в который попадает момент времени.
    pub fn frame_index_at(self, time: Time) -> u64 {
        // Отрицательного времени в документе нет: такой случай считаем нулевым кадром.
        if time.is_negative() {
            return 0;
        }
        // Считаем число кадров числителем: тики, умноженные на числитель частоты.
        let scaled = i128::from(time.ticks()) * i128::from(self.fps.numerator());
        // Делим на знаменатель частоты и на длину секунды в тиках.
        let per_frame = i128::from(self.fps.denominator()) * i128::from(TICKS_PER_SECOND);
        // Номер кадра округляется вниз, как на настоящем таймлайне: кадр уже начался.
        let index = scaled / per_frame;
        // Приводим результат к беззнаковому счётчику кадров.
        u64::try_from(index).unwrap_or(u64::MAX)
    }

    // Готовим подпись частоты кадров для статусной строки: "30" или "29.97".
    pub fn label(self) -> String {
        // Показываем дробь без лишних нулей на конце.
        self.fps.as_label()
    }
}

// Параметры звуковой дорожки проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AudioSettings {
    // Частота дискретизации в герцах.
    sample_rate_hz: u32,
    // Число каналов звука.
    channels: u16,
}

// Реализация создания параметров звука.
impl AudioSettings {
    // Создаём параметры звука с проверкой знаменателя формата.
    pub fn new(sample_rate_hz: u32, channels: u16) -> Result<Self, ModelError> {
        // Нулевая частота дискретизации или ноль каналов не описывают звук.
        if sample_rate_hz == 0 || channels == 0 {
            return Err(ModelError::ZeroAudioFormat);
        }
        // Собираем проверенные параметры.
        Ok(Self {
            // Частота дискретизации проекта.
            sample_rate_hz,
            // Число каналов проекта.
            channels,
        })
    }

    // Отдаём частоту дискретизации: по ней считаются границы звуковых сэмплов.
    pub const fn sample_rate_hz(self) -> u32 {
        // Возвращаем сохранённую частоту.
        self.sample_rate_hz
    }

    // Отдаём число каналов звука.
    pub const fn channels(self) -> u16 {
        // Возвращаем сохранённое число каналов.
        self.channels
    }
}

// Параметры звука по умолчанию: 48 кГц, два канала.
impl Default for AudioSettings {
    // Возвращаем формат, принятый для видеомонтажа.
    fn default() -> Self {
        // Собираем параметры с проверенными константами.
        Self {
            // Частота дискретизации 48 000 Гц делит секунду тиков без остатка.
            sample_rate_hz: 48_000,
            // Стерео.
            channels: 2,
        }
    }
}

// Настройки проекта: то, что определяет координаты кадра, кадровую сетку и звук.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProjectSettings {
    // Размер кадра проекта.
    frame_size: FrameSize,
    // Частота кадров проекта.
    frame_rate: FrameRate,
    // Параметры звуковой дорожки проекта.
    audio: AudioSettings,
}

// Настройки по умолчанию: 1920×1080, 30 кадров в секунду, 48 кГц стерео.
impl Default for ProjectSettings {
    // Возвращаем эталонные настройки desktop-монтажа.
    fn default() -> Self {
        // Собираем настройки с проверенными константами: ошибка здесь невозможна.
        Self {
            // Эталонный размер кадра 1920×1080.
            frame_size: DEFAULT_FRAME_SIZE,
            // Эталонная частота 30 кадров в секунду.
            frame_rate: DEFAULT_FRAME_RATE,
            // Эталонный звук 48 кГц стерео.
            audio: DEFAULT_AUDIO_SETTINGS,
        }
    }
}

// Размер кадра по умолчанию: горизонтальный кадр 1920×1080.
const DEFAULT_FRAME_SIZE: FrameSize = FrameSize {
    // Ширина эталонного кадра.
    width: 1920,
    // Высота эталонного кадра.
    height: 1080,
};

// Частота кадров по умолчанию: 30 кадров в секунду.
const DEFAULT_FRAME_RATE: FrameRate = FrameRate {
    // Целая частота задаётся дробью со знаменателем один.
    fps: Rational::whole(30),
};

// Параметры звука по умолчанию: 48 кГц стерео.
const DEFAULT_AUDIO_SETTINGS: AudioSettings = AudioSettings {
    // Обычная частота дискретизации видео.
    sample_rate_hz: 48_000,
    // Два канала звука.
    channels: 2,
};

// Реализация создания и чтения настроек проекта.
impl ProjectSettings {
    // Собираем настройки из уже проверенных частей.
    pub fn new(frame_size: FrameSize, frame_rate: FrameRate, audio: AudioSettings) -> Self {
        // Части проверены своими конструкторами, складываем их вместе.
        Self {
            // Размер кадра проекта.
            frame_size,
            // Частота кадров проекта.
            frame_rate,
            // Параметры звука проекта.
            audio,
        }
    }

    // Отдаём размер кадра проекта.
    pub const fn frame_size(self) -> FrameSize {
        // Возвращаем размер кадра.
        self.frame_size
    }

    // Отдаём частоту кадров проекта.
    pub const fn frame_rate(self) -> FrameRate {
        // Возвращаем частоту кадров.
        self.frame_rate
    }

    // Отдаём параметры звука проекта.
    pub const fn audio(self) -> AudioSettings {
        // Возвращаем частоту дискретизации и число каналов.
        self.audio
    }

    // Готовим подпись настроек для статусной строки: "1920×1080 30fps".
    pub fn label(self) -> String {
        // Склеиваем размер кадра и частоту кадров в одну честную подпись.
        format!("{} {}fps", self.frame_size.label(), self.frame_rate.label())
    }
}

// Тесты настроек: размеры кадра, точные частоты и звук.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля настроек.
    use super::*;
    // Импортируем точное время для проверок длительности кадра.
    use crate::model::time::{TICKS_PER_SECOND, Time};

    // Проверяем вырожденные настройки: их нельзя принять молча.
    #[test]
    // Тест валидации настроек.
    fn degenerate_settings_are_rejected() {
        // Кадр нулевой ширины не существует.
        assert_eq!(FrameSize::new(0, 1080), Err(ModelError::ZeroFrameSize));
        // Частота кадров не может быть нулевой.
        assert_eq!(FrameRate::whole(0), Err(ModelError::ZeroFrameRate));
        // Точка входа знаменателя тоже не задаёт частоту.
        assert_eq!(FrameRate::new(30_000, 0), Err(ModelError::ZeroFrameRate));
        // Нулевая частота дискретизации звука не описывает дорожку.
        assert_eq!(AudioSettings::new(0, 2), Err(ModelError::ZeroAudioFormat));
        // Ноль каналов тоже не описывает дорожку.
        assert_eq!(
            AudioSettings::new(48_000, 0),
            Err(ModelError::ZeroAudioFormat)
        );
    }

    // Проверяем, что типовые частоты кадров дают точную длительность кадра.
    #[test]
    // Тест 25, 30 и 30000/1001 кадров в секунду.
    fn typical_frame_rates_are_exact() {
        // При 25 кадрах в секунду кадр длится ровно одну двадцать пятую секунды.
        assert_eq!(
            FrameRate::whole(25).unwrap().frame_duration().ticks(),
            TICKS_PER_SECOND / 25
        );
        // При 30 кадрах в секунду кадр длится ровно одну тридцатую секунды.
        assert_eq!(
            FrameRate::whole(30).unwrap().frame_duration().ticks(),
            TICKS_PER_SECOND / 30
        );
        // При 30000/1001 кадр длится 1001/30000 секунды без потери точности.
        assert_eq!(
            FrameRate::new(30_000, 1001)
                .unwrap()
                .frame_duration()
                .ticks(),
            TICKS_PER_SECOND / 30_000 * 1001
        );
    }

    // Проверяем, что двадцать пять кадров дают ровно одну секунду.
    #[test]
    // Тест кадровой сетки.
    fn frames_add_up_to_exact_second() {
        // Берём частоту 25 кадров в секунду.
        let rate = FrameRate::whole(25).unwrap();
        // Считаем длительность одного кадра.
        let frame = rate.frame_duration();
        // Умножаем на число кадров в секунде.
        let second = frame.multiplied(Rational::whole(25)).unwrap();
        // Утверждаем ровно одну секунду без накопления погрешности.
        assert_eq!(second.ticks(), TICKS_PER_SECOND);
        // Утверждаем, что момент ровно на секунде — это кадр номер двадцать пять.
        assert_eq!(rate.frame_index_at(Time::from_ticks(TICKS_PER_SECOND)), 25);
        // Утверждаем, что кадр перед секундой относится к двадцать четвёртому кадру.
        assert_eq!(
            rate.frame_index_at(frame.multiplied(Rational::whole(24)).unwrap()),
            24
        );
    }

    // Проверяем подписи настроек для статусной строки.
    #[test]
    // Тест подписи размера и частоты.
    fn settings_label_shows_frame_and_rate() {
        // Собираем горизонтальные настройки 1920×1080 при 30 кадрах в секунду.
        let settings = ProjectSettings::default();
        // Утверждаем честную подпись из настоящих данных проекта.
        assert_eq!(settings.label(), "1920×1080 30fps");
        // Собираем вертикальный проект 1080×1920 при телевизионной частоте.
        let vertical = ProjectSettings::new(
            // Размер кадра перевёрнут для вертикального видео.
            FrameSize::new(1080, 1920).unwrap(),
            // Телевизионная частота не округляется до целого.
            FrameRate::new(30_000, 1001).unwrap(),
            // Параметры звука оставляем обычными.
            AudioSettings::default(),
        );
        // Утверждаем, что подпись показывает вертикальный кадр и точную частоту.
        assert_eq!(vertical.label(), "1080×1920 29.97fps");
    }

    // Проверяем подпись соотношения сторон: превью больше не держит константу 16:9.
    #[test]
    // Тест подписи соотношения сторон.
    fn aspect_label_follows_project_frame() {
        // Горизонтальный кадр даёт привычные шестнадцать к девяти.
        assert_eq!(FrameSize::new(1920, 1080).unwrap().aspect_label(), "16:9");
        // Вертикальный кадр даёт обратное соотношение.
        assert_eq!(FrameSize::new(1080, 1920).unwrap().aspect_label(), "9:16");
        // Некруглый кадр сокращается на общий делитель.
        assert_eq!(FrameSize::new(1000, 500).unwrap().aspect_label(), "2:1");
    }
}
