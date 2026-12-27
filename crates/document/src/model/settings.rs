//! Настройки проекта: размер кадра, точная частота кадров и параметры звука.
//! Это данные документа, а не оформления окна: они попадут в файл проекта.

// Импортируем причину отказа модели: настройки тоже валидируются.
use crate::model::error::ModelError;
use crate::model::motion_blur::MotionBlur;
use crate::model::sound_mix::Volume;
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

    /// Употребительные частоты кино, телевидения и камер, от меньшей к большей.
    pub fn common() -> impl Iterator<Item = Self> {
        [
            (24_000, 1001),
            (24, 1),
            (25, 1),
            (30_000, 1001),
            (30, 1),
            (50, 1),
            (60_000, 1001),
            (60, 1),
        ]
        .into_iter()
        .filter_map(|(numerator, denominator)| Self::new(numerator, denominator).ok())
    }

    /// Употребительная частота, которую на самом деле имеет измеренная: камера пишет чуть
    /// неровно. `None` — ничего близкого: замедленная съёмка или рваная запись экрана.
    pub fn closest_common(self) -> Option<Self> {
        /// Меньше половины расстояния между 24 и 25, но больше неровности любой камеры.
        const TOLERANCE: f64 = 0.005;
        let deviation = |common: &Self| (self.fps.as_f64() / common.fps.as_f64() - 1.0).abs();
        Self::common()
            .filter(|common| deviation(common) <= TOLERANCE)
            .min_by(|left, right| deviation(left).total_cmp(&deviation(right)))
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

    /// Начало кадра, который виден в момент `time`.
    pub fn frame_start_at(self, time: Time) -> Time {
        self.start_of_frame(self.frame_index_at(time))
    }

    /// Ближайшая граница кадра: на неё встаёт то, что ведут мышью.
    pub fn nearest_frame_start(self, time: Time) -> Time {
        let start = self.frame_start_at(time);
        let next = self.start_of_frame(self.frame_index_at(time).saturating_add(1));
        let passed = time.ticks().saturating_sub(start.ticks());
        if passed.saturating_mul(2) < next.ticks().saturating_sub(start.ticks()) {
            start
        } else {
            next
        }
    }

    // Округление вверх: начало кадра не должно попасть в конец предыдущего.
    fn start_of_frame(self, index: u64) -> Time {
        let scaled =
            i128::from(index) * i128::from(self.fps.denominator()) * i128::from(TICKS_PER_SECOND);
        let rate = i128::from(self.fps.numerator());
        let ticks = (scaled + rate - 1) / rate;
        Time::from_ticks(i64::try_from(ticks).unwrap_or(i64::MAX))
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
    /// Общая громкость проекта.
    master: Volume,
    /// Выше этого уровня звук не выходит.
    ceiling: Volume,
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
            master: Volume::UNITY,
            ceiling: Volume::UNITY,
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

    pub const fn master(self) -> Volume {
        self.master
    }

    pub const fn with_master(mut self, master: Volume) -> Self {
        self.master = master;
        self
    }

    /// Потолок пиков. Предел цифрового звука — самый высокий из возможных.
    pub const fn ceiling(self) -> Volume {
        self.ceiling
    }

    pub fn with_ceiling(mut self, ceiling: Volume) -> Self {
        self.ceiling = ceiling.min(Volume::UNITY);
        self
    }

    /// Тот же формат звука с общим выходом из `other`: громкостью и потолком.
    pub const fn with_output_of(mut self, other: Self) -> Self {
        self.master = other.master;
        self.ceiling = other.ceiling;
        self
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
            master: Volume::UNITY,
            ceiling: Volume::UNITY,
        }
    }
}

// Качество кадра предпросмотра: это свойство проекта, а не фиктивная подпись панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
// Объявляем доступные режимы качества preview.
pub enum PreviewQuality {
    // Черновой режим снижает размер запрашиваемого кадра и уменьшает работу исполнителя.
    Draft,
    // Полный режим просит кадр в размере проекта.
    Full,
}

// Реализация перечисления качества preview.
impl PreviewQuality {
    // Все варианты в стабильном порядке для меню выбора.
    pub const ALL: [Self; 2] = [Self::Draft, Self::Full];

    // Отдаём короткую подпись текущего режима.
    pub const fn label(self) -> &'static str {
        // Выбираем подпись по конкретному качеству.
        match self {
            // Черновое качество.
            Self::Draft => "Draft",
            // Полное качество.
            Self::Full => "Full",
        }
    }

    // Выбираем фактический размер кадра preview из качества и геометрии проекта.
    pub const fn frame_size(self, project_size: FrameSize) -> FrameSize {
        // Полное качество не меняет геометрию запроса.
        match self {
            // Черновой режим уменьшает обе стороны вдвое, округляя нечётную сторону вверх.
            Self::Draft => FrameSize {
                width: project_size.width.div_ceil(2),
                height: project_size.height.div_ceil(2),
            },
            // Полный режим сохраняет размер проекта.
            Self::Full => project_size,
        }
    }
}

// Готовые пропорции кадра: выбор меняет настоящую геометрию проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
// Объявляем пресеты соотношения сторон.
pub enum FrameAspectPreset {
    // Обычный широкий кадр.
    Wide,
    // Классический телевизионный кадр.
    Classic,
    // Квадратный кадр.
    Square,
    // Вертикальный кадр.
    Portrait,
}

// Реализация пресетов соотношения сторон.
impl FrameAspectPreset {
    // Все пресеты в устойчивом порядке для меню.
    pub const ALL: [Self; 4] = [Self::Wide, Self::Classic, Self::Square, Self::Portrait];

    // Отдаём видимую подпись пропорции.
    pub const fn label(self) -> &'static str {
        // Выбираем подпись по пресету.
        match self {
            // Широкий кадр.
            Self::Wide => "16:9",
            // Классический кадр.
            Self::Classic => "4:3",
            // Квадрат.
            Self::Square => "1:1",
            // Вертикальный кадр.
            Self::Portrait => "9:16",
        }
    }

    // Собираем стандартный размер кадра, который реализует выбранную пропорцию.
    pub const fn frame_size(self) -> FrameSize {
        // Выбираем валидные размеры пресетов без повторной проверки конструктором.
        match self {
            // Широкий Full HD.
            Self::Wide => FrameSize {
                width: 1920,
                height: 1080,
            },
            // Классический кадр с высотой Full HD.
            Self::Classic => FrameSize {
                width: 1440,
                height: 1080,
            },
            // Квадрат с высотой Full HD.
            Self::Square => FrameSize {
                width: 1080,
                height: 1080,
            },
            // Вертикальный Full HD.
            Self::Portrait => FrameSize {
                width: 1080,
                height: 1920,
            },
        }
    }
}

/// У каких клипов ключи появления и ухода держатся за края, когда меняется длина клипа. У
/// отдельного клипа это можно решить иначе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KeepEnds {
    /// У титров, фото, стоп-кадров и слоёв.
    #[default]
    Graphics,
    /// И у съёмки тоже.
    Everything,
    /// Ключи всегда остаются на своих кадрах.
    Nothing,
}

impl KeepEnds {
    pub const ALL: [Self; 3] = [Self::Graphics, Self::Everything, Self::Nothing];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Graphics => "Titles and photos",
            Self::Everything => "All clips",
            Self::Nothing => "Never",
        }
    }
}

// Настройки проекта: то, что определяет координаты кадра, кадровую сетку и звук.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProjectSettings {
    // Размер кадра проекта.
    frame_size: FrameSize,
    /// Кадр, в который вписан материал при 100 %, если он не тот, что на экране. Так бывает только у
    /// документа, показанного в другом формате: маски, булавки и обрезка меряют картинку, а она прежняя.
    material_frame: Option<FrameSize>,
    // Частота кадров проекта.
    frame_rate: FrameRate,
    // Параметры звуковой дорожки проекта.
    audio: AudioSettings,
    // Качество кадров preview: сохраняется вместе с проектом и влияет на запрос медиасервису.
    preview_quality: PreviewQuality,
    keep_ends: KeepEnds,
    motion_blur: MotionBlur,
}

// Настройки по умолчанию: 1920×1080, 30 кадров в секунду, 48 кГц стерео.
impl Default for ProjectSettings {
    // Возвращаем эталонные настройки desktop-монтажа.
    fn default() -> Self {
        // Собираем настройки с проверенными константами: ошибка здесь невозможна.
        Self {
            // Эталонный размер кадра 1920×1080.
            frame_size: DEFAULT_FRAME_SIZE,
            material_frame: None,
            // Эталонная частота 30 кадров в секунду.
            frame_rate: DEFAULT_FRAME_RATE,
            // Эталонный звук 48 кГц стерео.
            audio: DEFAULT_AUDIO_SETTINGS,
            // Полное качество preview сохраняет текущий вид нового проекта без сюрпризов.
            preview_quality: PreviewQuality::Full,
            keep_ends: KeepEnds::default(),
            motion_blur: MotionBlur::default(),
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
    master: Volume::UNITY,
    ceiling: Volume::UNITY,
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
            material_frame: None,
            // Частота кадров проекта.
            frame_rate,
            // Параметры звука проекта.
            audio,
            // Новые проекты и старый конструктор начинают с полного качества preview.
            preview_quality: PreviewQuality::Full,
            keep_ends: KeepEnds::default(),
            motion_blur: MotionBlur::default(),
        }
    }

    /// У каких клипов появление и уход держатся за края.
    pub const fn keep_ends(self) -> KeepEnds {
        self.keep_ends
    }

    pub const fn with_keep_ends(self, keep_ends: KeepEnds) -> Self {
        Self { keep_ends, ..self }
    }

    /// Смазаны ли клипы, которые движутся по кадру.
    pub const fn motion_blur(self) -> MotionBlur {
        self.motion_blur
    }

    pub const fn with_motion_blur(self, motion_blur: MotionBlur) -> Self {
        Self {
            motion_blur,
            ..self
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

    // Отдаём сохранённое качество кадров preview.
    pub const fn preview_quality(self) -> PreviewQuality {
        // Возвращаем режим без копирования.
        self.preview_quality
    }

    // Собираем копию настроек с другим размером кадра проекта.
    pub const fn with_frame_rate(self, frame_rate: FrameRate) -> Self {
        Self { frame_rate, ..self }
    }

    /// Те же настройки с другими параметрами звука.
    pub const fn with_audio(mut self, audio: AudioSettings) -> Self {
        self.audio = audio;
        self
    }

    /// Кадр, которым меряют материал: в него он вписан при масштабе 100 %, и от его краёв отсчитана обрезка.
    pub const fn material_frame(self) -> FrameSize {
        match self.material_frame {
            Some(frame) => frame,
            None => self.frame_size,
        }
    }

    /// Те же настройки, где материал меряют кадром `frame`.
    pub fn with_material_frame(self, frame: FrameSize) -> Self {
        Self {
            material_frame: (frame != self.frame_size).then_some(frame),
            ..self
        }
    }

    /// Настройки содержимого составных клипов: оно живёт в кадре материала.
    pub const fn of_nested(self) -> Self {
        Self {
            frame_size: self.material_frame(),
            material_frame: None,
            ..self
        }
    }

    pub const fn with_frame_size(self, frame_size: FrameSize) -> Self {
        // Заменяем только геометрию кадра, сохраняя частоту, звук и качество preview.
        Self { frame_size, ..self }
    }

    // Собираем копию настроек с другим качеством preview.
    pub const fn with_preview_quality(self, preview_quality: PreviewQuality) -> Self {
        // Заменяем только качество preview, не меняя геометрию и параметры аудио.
        Self {
            preview_quality,
            ..self
        }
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

    // Проверяем, что качество preview хранится в проекте и меняет фактический размер запроса.
    #[test]
    // Тест качеств draft/full и явного пресета соотношения сторон.
    fn preview_quality_and_aspect_are_project_settings() {
        // Полное качество не уменьшает кадр проекта.
        let full = PreviewQuality::Full.frame_size(FrameSize::new(1920, 1080).unwrap());
        // Размер full совпадает с размером документа.
        assert_eq!(full, FrameSize::new(1920, 1080).unwrap());
        // Draft уменьшает каждую ось вдвое до отправки provider.
        let draft = PreviewQuality::Draft.frame_size(FrameSize::new(1920, 1080).unwrap());
        // Размер draft меньше, но сохраняет соотношение.
        assert_eq!(draft, FrameSize::new(960, 540).unwrap());
        // Устанавливаем draft только через immutable настройки проекта.
        let settings = ProjectSettings::default().with_preview_quality(PreviewQuality::Draft);
        // Новый режим доступен читающему коду без отдельного UI-флага.
        assert_eq!(settings.preview_quality(), PreviewQuality::Draft);
        // Вертикальный пресет задаёт геометрию проекта, а не косметику preview.
        assert_eq!(
            FrameAspectPreset::Portrait.frame_size(),
            FrameSize::new(1080, 1920).unwrap()
        );
    }
}
