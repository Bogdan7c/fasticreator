//! Проект и таймлайн: дорожки, клипы и маркеры как чистые данные.
//! Никакого egui здесь нет: панели получают эти типы только для чтения,
//! а изменения документа идут через команды `crate::editor`.
//!
//! Два правила времени, на которых держится вся модель:
//! 1. У клипа хранится диапазон на таймлайне, точка входа в источник и скорость.
//! 2. Диапазон источника не хранится отдельным полем, а выводится из первых двух,
//!    поэтому в документе нет двух противоречащих друг другу значений времени.
//!
//! Чтение типов живёт в этом файле, а монтажные команды владельца документа —
//! в подмодуле [`editing`]: правки собраны рядом друг с другом и видны целиком.

// Импортируем стиль клипа: внешний вид живёт отдельно от времени.
use crate::model::clip_style::ClipStyle;
use crate::model::ear::HeardSounds;
use crate::model::motion_blur::ClipBlur;
use crate::model::physics::{BodyBoard, Physics};
use crate::model::shape::Shape;
use crate::model::simulation::Simulation;
use crate::model::sound_care::{Ducking, RoleChoice, VoiceCare};
use crate::model::sound_mix::{Balance, TrackMix, Volume};
use crate::model::speech_fixes::SpeechFixes;
use crate::model::steadiness::{Steadiness, SteadyPictures};
// Импортируем творческие данные клипа и переходы проекта.
use crate::model::creative::{EffectStack, Transition};
use crate::model::text::{SubtitleOrigin, TextEditError, TextPresentation, WordTimes};
// Импортируем типизированные keyframe-дорожки и их причины отказа.
use crate::model::frame_place::FramePlaces;
use crate::model::keyframe::{ClipKeyframes, KeyframeError};
use crate::model::mask::MaskStack;
use crate::model::motion::{ClipMotions, Motion, MotionKind};
// Импортируем причину отказа модели: производные величины клипа тоже проверяются.
use crate::model::error::ModelError;
// Импортируем устойчивые идентификаторы документа.
use crate::model::belonging::Belonging;
use crate::model::beside::Beside;
use crate::model::copies::Copies;
use crate::model::ids::{
    ClipId, CompoundId, EffectId, IdAllocator, LinkGroupId, MediaId, TrackId, TransitionId,
};
use crate::model::matte::Matte;
use crate::model::outside::OutsideChoices;
use crate::model::pins::Pins;
use crate::model::repaint::Repaint;
// Импортируем маркер линейки: это содержимое проекта, а не состояние интерфейса.
use crate::model::marker::Marker;
// Импортируем реестр медиаисточников и сам источник.
use crate::model::media::{MediaKind, MediaLibrary, MediaSource};
// Импортируем точную дробь для скорости клипа.
use crate::model::rational::Rational;
// Импортируем настройки проекта: размер кадра, частоту кадров и звук.
use crate::model::settings::{FrameSize, ProjectSettings};
use crate::model::speed_curve::{SpeedCurve, SpeedRendering};
// Импортируем точную модель времени и полуоткрытые интервалы.
use crate::model::table::Tables;
use crate::model::time::{Time, TimeRange};
use crate::model::tracking::{Follow, TrackedObjects};

// Подмодуль монтажных команд: единственные места, где документ меняется.
mod adjustment;
mod editing;
mod ends;
// Производный индекс интервалов принадлежит дорожке и учитывает перекрытия клипов.
mod clip_intervals;
/// Составные клипы: монтаж внутри монтажа.
mod compound;
// Буфер копирования клипов: модель сохраняет и вставляет фрагменты без участия UI.
mod captions;
mod clipboard;
mod tables;
// Подмодуль типизированных текстовых свойств, effect stack и переходов.
mod creative;
// Подмодуль работы с источниками: кто их использует и как они уходят из проекта.
mod source_color;
mod source_edits;
pub(crate) mod sources;
// Подмодуль проверки места под правку: влезет ли клип сюда и кто ему мешает.
mod animate;
pub(in crate::model) mod ears;
mod fine_trim;
mod first_clip;
mod formulas;
mod frames;
mod keyframes;
pub(in crate::model) mod leads;
mod leaning;
mod matter;
mod mattes;
mod media_insert;
mod motion;
mod occupied;
mod operations;
mod pinning;
mod placement;
mod presence;
mod recording;
mod volume_line;
// Подмодуль связанных клипов: последствия правки одного экземпляра для его пары.
mod link;
mod magnetic_move;
mod masks;
mod title_behind;
// Подмодуль магнита главной дорожки: сдвиг следующих клипов вместе с правкой.
mod retime;
mod ripple;
mod ripple_start;
// Разрез нескольких клипов в одной точке.
mod bare;
mod belongs;
mod beside;
mod copying;
mod grips;
mod lay;
mod outside;
mod paints;
mod parcel;
mod path_edit;
mod per_row;
mod physics;
mod picture_spot;
mod seating;
mod shapes;
mod shared_effects;
mod sights;
mod simulations;
mod smear;
mod speech_edit;
mod speech_fix;
mod split;
mod steady;
mod titles;
mod track_cleanup;
mod track_effects;
mod track_repair;
mod trackable;
mod tracking;
mod transitions;
mod voice_takes;
mod wraps;
// Подмодуль сборки документа из внешнего описания: сюда приходит файл проекта.
pub mod restore;
// Подмодуль тестов документа: собирается только для cargo test.
#[cfg(test)]
mod adjustment_tests;
#[cfg(test)]
mod speed_curve_tests;
#[cfg(test)]
mod tests;

// Отдаём наружу план правки и его шаги: их читают интерфейс и жест таймлайна.
pub use adjustment::stream_of;
pub use animate::MotionEdit;
pub use beside::LineUp;
pub use captions::{Caption, CaptionDress, CaptionEdit};
#[cfg(any(test, feature = "test-support"))]
pub use compound::FoldedClips;
pub use compound::{
    Compound, CompoundOpError, Dressing, FoldedPicture, Joined, Look, LookEdit, LostOnUnfold,
    MontageView, SequenceId, Stage, Surrounded, TemplateMark, Viewpoint,
};
pub use ends::{ClipEnds, EndLengths, EndMarks};
pub use fine_trim::{FineTrim, FineTrimKind};
pub use frames::{Formats, FrameEdit, FrameFormat, SafeZone};
pub use lay::{LaidArea, Laying};
pub use magnetic_move::MagneticMove;
pub use masks::MaskEdit;
pub use media_insert::{InsertedClip, InsertedMedia, MediaPlace, NewTrackPlace};
pub use motion::{ClipMotion, SpeedStretch};
pub use occupied::{NewRow, OccupiedSpot, Settled, TakenSpot};
pub use operations::GapPolicy;
pub use outside::{ListedKnob, OutsideEdit, OutsideListEdit};
pub use paints::Swatch;
pub use parcel::Delivery;
pub use path_edit::{PathEdit, PlaceAxes};
pub use physics::PHYSICS_STEPS;
pub use picture_spot::PictureSpot;
pub use placement::{EditPlan, EditStep, PlacedClip, Placement, PlannedClip, ShiftPlan};
pub use presence::ClipFades;
pub use recording::{HandCare, KnobTake};
pub use retime::ClipPace;
pub use seating::Seating;
pub use shared_effects::ShareTarget;
pub use sights::{ClipSights, HeldEnds, WatchedSurface};
pub use source_edits::{Material, SourceEdit};
pub use speech_edit::CutPlace;
pub use tables::{CellEdit, TableEdit, TableOutcome};
pub use title_behind::TitleBehind;
pub use track_cleanup::TrackCleanup;
pub use track_effects::TrackEffectChange;
pub use track_repair::TrackRepair;
pub use trackable::{DrawnBox, ObjectOnClip, TrackFor, TrackPlace};
pub use tracking::{Follower, TrackingEdit, TrackingOutcome};
pub use voice_takes::TakePlace;
pub use volume_line::VolumeLine;
pub use wraps::{FittedFrames, WrappedTitle};
// Буфер clipboard остаётся модельным значением: UI хранит его, но не видит внутренности клипов.
pub use clipboard::ClipClipboard;
// Отдаём наружу правку главной дорожки, политику связи и ответ магнита на неё.
pub use ripple::{LinkPolicy, RippleEdit, RipplePlan};

// Тип дорожки: чем она является по смыслу монтажа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем виды дорожек нейтральными именами.
pub enum TrackKind {
    // Основная видеодорожка с миниатюрами.
    Video,
    // Узкая дорожка подписей и заголовков.
    Text,
    // Аудиодорожка с волной.
    Audio,
}

// Реализация чтения вида дорожки: подпись нужна предпросмотру переноса.
impl TrackKind {
    // Подпись вида дорожки для подсказок: она совпадает с колонкой заголовков.
    pub fn label(self) -> &'static str {
        // Выбираем строку по виду дорожки.
        match self {
            // Видеодорожка принимает видео и картинки.
            Self::Video => "video",
            // Текстовая дорожка принимает подписи.
            Self::Text => "text",
            // Звуковая дорожка принимает звук.
            Self::Audio => "audio",
        }
    }
}

// Край клипа, который обрезает пользователь командой trim.
// Края различаются смыслом: левый край меняет точку входа в материал, правый — длительность.
// Края строит интерфейс: зоны захвата у краёв плашки дают жест обрезки (шаг 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем края нейтральными именами.
pub enum ClipEdge {
    // Левая граница клипа на таймлайне.
    Start,
    // Правая граница клипа на таймлайне.
    End,
}

// Итог правки значения: изменила ли она документ.
// Нужен, чтобы повторная запись того же значения не создавала запись истории и новой ревизии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем два честных исхода правки.
pub enum EditOutcome {
    // Значение действительно изменилось.
    Changed,
    // Значение уже было таким: документ остался прежним.
    Unchanged,
}

impl EditOutcome {
    pub(crate) const fn of(changed: bool) -> Self {
        if changed {
            Self::Changed
        } else {
            Self::Unchanged
        }
    }

    /// Изменилось ли хоть что-то из двух правок.
    pub(super) const fn or(self, other: Self) -> Self {
        match self {
            Self::Changed => Self::Changed,
            Self::Unchanged => other,
        }
    }
}

// Состояние дорожки, которое просит применить интерфейс.
// Вариант называет, чем именно управляет кнопка заголовка, а значение — целевое состояние.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем управляемые состояния дорожки.
pub enum TrackState {
    // Глаз в заголовке: показывать дорожку на холсте или скрыть.
    Visibility(bool),
    // Замок в заголовке: разрешить или запретить правки клипов дорожки.
    Lock(bool),
    // Динамик в заголовке: включить или выключить звук дорожки.
    Muted(bool),
    /// Слушать только дорожки с этой отметкой.
    Solo(bool),
    Volume(Volume),
    Balance(Balance),
    /// Чем занята звуковая дорожка.
    Role(RoleChoice),
    /// Насколько дорожка уступает речи.
    Ducking(Ducking),
}

// Сколько тысячных долей множителя хранит скорость: слайдер не должен давать «мусорные» дроби.
const SPEED_SCALE: u64 = 1000;

// Постоянная положительная скорость клипа.
// Значение означает, сколько секунд источника приходится на одну секунду таймлайна.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Speed {
    // Точное отношение «секунды источника / секунды таймлайна», всегда положительное.
    ratio: Rational,
}

// Реализация создания и чтения скорости.
impl Speed {
    // Обычная скорость: секунда источника равна секунде таймлайна.
    pub const NORMAL: Self = Self {
        // Скорость 1x как точная дробь.
        ratio: Rational::whole(1),
    };

    // Создаём скорость из множителя интерфейса: 0.5x, 1.25x, 2x.
    pub fn from_multiplier(multiplier: f32) -> Result<Self, ModelError> {
        // Нечисловой, нулевой и отрицательный множитель скоростью не является.
        if !multiplier.is_finite() || multiplier <= 0.0 {
            return Err(ModelError::InvalidSpeed);
        }
        // Переводим множитель в тысячные доли: так слайдер даёт предсказуемые значения.
        let thousandths = (multiplier * SPEED_SCALE as f32).round();
        // Значение меньше половины тысячной не задаёт положительную скорость.
        if thousandths < 1.0 {
            return Err(ModelError::InvalidSpeed);
        }
        // Собираем точную дробь скорости из тысячных долей.
        let ratio = Rational::new(thousandths as u64, SPEED_SCALE)
            // Дробь нуля уже отсечена проверкой выше.
            .ok_or(ModelError::InvalidSpeed)?;
        // Проверяем и возвращаем скорость тем же правилом, что и точную дробь из файла.
        Self::from_ratio(ratio)
    }

    // Создаём скорость из точной дроби.
    // Так приходит скорость, записанная в файле проекта: дробь не проходит через число с плавающей точкой.
    pub fn from_ratio(ratio: Rational) -> Result<Self, ModelError> {
        // Нулевая дробь не задаёт движение материала.
        if ratio.is_zero() {
            return Err(ModelError::InvalidSpeed);
        }
        // Возвращаем точную скорость без округления.
        Ok(Self { ratio })
    }

    // Отдаём точное отношение для арифметики времени.
    pub const fn ratio(self) -> Rational {
        // Возвращаем сохранённую дробь.
        self.ratio
    }

    // Отдаём множитель для интерфейса.
    #[cfg(any(test, feature = "test-support"))]
    pub fn multiplier(self) -> f32 {
        // Переводим точную дробь в число: инспектору нужны проценты, а не тики.
        self.ratio.as_f64() as f32
    }
}

// Содержимое клипа: на что именно ссылается экземпляр на таймлайне.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipContent {
    // Экземпляр медиаисточника документа: сам файл остаётся отдельным объектом.
    Media(MediaId),
    // Собственный текст проекта: он не притворяется файлом и не требует источника.
    Text {
        // Текст, который покажет клип.
        text: String,
    },
    /// Фигура, нарисованная самим редактором.
    Shape(Box<Shape>),
    /// Частицы: каждая помнит свой путь, и кадр зависит от всего, что было до него.
    Simulation(Box<Simulation>),
    /// Вещество: вода, песок, снег. Ручки лежат в физике клипа, а картинку даёт общий расчёт мира.
    Matter,
    /// Сила: ветер, тяжесть, вихрь. Картинки у неё нет, а ручки лежат в физике клипа.
    Force,
    /// Своего материала нет: эффекты клипа меняют всё, что лежит под ним.
    Adjustment,
    /// Другой монтаж проекта, показанный одним клипом.
    Compound(CompoundId),
    /// Своей картинки нет: группа ведёт клипы, которые ей принадлежат.
    Group {
        /// Спрятаны ли на таймлайне дорожки её клипов.
        is_folded: bool,
    },
}

// Описание нового клипа: то, что команда вставки передаёт владельцу документа.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipSpec {
    // Подпись клипа: имя источника или название текста.
    name: String,
    // Содержимое клипа: медиаисточник или собственный текст.
    content: ClipContent,
    // Текстовое назначение и минимальный стиль. У media-клипа этого поля нет.
    text_presentation: Option<Box<TextPresentation>>,
    // Поток источника, который берёт клип: кадры или звук. У текста значения нет.
    stream: MediaKind,
    // Диапазон клипа на таймлайне: полуоткрытый `[начало, конец)`.
    timeline: TimeRange,
    // Точка входа в содержимое.
    source_start: Time,
    // Постоянная положительная скорость.
    speed: Speed,
    /// Движения нового клипа.
    motions: Vec<MotionKind>,
    /// Место и размер нового клипа. `None` — посередине кадра.
    style: Option<Box<ClipStyle>>,
    /// Физика нового клипа. Без неё нет только сил.
    physics: Option<Box<Physics>>,
}

// Реализация описаний для двух видов содержимого.
impl ClipSpec {
    // Описываем медиаклип: экземпляр уже существующего источника.
    pub fn media(
        // Подпись клипа в интерфейсе.
        name: &str,
        // Источник, из которого берётся материал.
        source: MediaId,
        // Диапазон клипа на таймлайне.
        timeline: TimeRange,
        // Точка входа в источник.
        source_start: Time,
        // Скорость воспроизведения.
        speed: Speed,
    ) -> Self {
        // Собираем описание медиаклипа с видеопотоком по умолчанию.
        //
        // Звуковой поток выбирается через [`ClipSpec::with_stream`] или [`ClipSpec::media_stream`]:
        // у источника с двумя потоками один и тот же `MediaId` даёт и ролик, и звуковую дорожку.
        Self::media_stream(
            name,
            source,
            MediaKind::Video,
            timeline,
            source_start,
            speed,
        )
    }

    // Выбираем поток источника: им же меняется вид материала клипа.
    pub fn with_stream(mut self, stream: MediaKind) -> Self {
        // Поток сохраняется вместе с прочими данными описания.
        self.stream = stream;
        // Возвращаем описание для цепочки вызовов.
        self
    }

    // Отдаём поток источника, который берёт клип.
    pub const fn stream(&self) -> MediaKind {
        // Поток выбирает вызывающий код: разбор его подтвердил.
        self.stream
    }

    /// Источник картинки клипа; `None` — клип без видео: звук или титр.
    pub(crate) fn picture_source(&self) -> Option<MediaId> {
        match (&self.content, self.stream) {
            (ClipContent::Media(media), MediaKind::Video) => Some(*media),
            _ => None,
        }
    }

    // Описываем медиаклип с явным потоком источника: ролик берёт кадры, звук берёт волну.
    pub fn media_stream(
        // Подпись клипа в интерфейсе.
        name: &str,
        // Источник, из которого берётся материал.
        source: MediaId,
        // Поток источника: его обязан выбрать вызывающий код, а не вывести из имени файла.
        stream: MediaKind,
        // Диапазон клипа на таймлайне.
        timeline: TimeRange,
        // Точка входа в источник.
        source_start: Time,
        // Скорость воспроизведения.
        speed: Speed,
    ) -> Self {
        // Собираем описание медиаклипа.
        Self {
            // Копируем подпись в owned-строку.
            name: name.to_string(),
            // Ссылка на источник вместо копии файла.
            content: ClipContent::Media(source),
            text_presentation: None,
            // Поток источника: им определяется вид материала клипа.
            stream,
            // Диапазон уже проверен типом.
            timeline,
            // Точка входа в источник.
            source_start,
            // Постоянная скорость клипа.
            speed,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }

    /// Берёт из материала только кусок: он идёт с `source_start` и занимает `timeline`.
    pub fn cut_to(mut self, timeline: TimeRange, source_start: Time) -> Self {
        self.timeline = timeline;
        self.source_start = source_start;
        self
    }

    /// Клип сразу встаёт в кадре так, как в `style`.
    pub fn with_style(mut self, style: ClipStyle) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    /// Описывает клип с фигурой: источника и точки входа у него нет.
    pub fn shape(shape: Shape, timeline: TimeRange) -> Self {
        Self {
            name: shape.kind().label().to_owned(),
            content: ClipContent::Shape(Box::new(shape)),
            text_presentation: None,
            stream: MediaKind::Video,
            timeline,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }

    /// Описывает клип с частицами. Точка входа у них есть: это часы расчёта.
    pub fn simulation(name: &str, simulation: Simulation, timeline: TimeRange) -> Self {
        Self {
            name: name.to_owned(),
            content: ClipContent::Simulation(Box::new(simulation)),
            text_presentation: None,
            stream: MediaKind::Video,
            timeline,
            source_start: Simulation::ORIGIN,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }

    // Описываем текстовый клип: источника и точки входа у него нет.
    pub fn text(
        // Подпись клипа в интерфейсе.
        name: &str,
        // Текст, который покажет клип.
        text: &str,
        // Диапазон клипа на таймлайне.
        timeline: TimeRange,
    ) -> Self {
        // Собираем описание текстового клипа.
        Self {
            // Копируем подпись в owned-строку.
            name: name.to_string(),
            // Текст живёт прямо в документе, а не в мнимом файле.
            content: ClipContent::Text {
                // Копируем текст в owned-строку.
                text: text.to_string(),
            },
            // Обычный текстовый клип получает отдельное назначение и минимальный стиль.
            text_presentation: Some(Box::new(TextPresentation::title())),
            // У текста потока нет: значение несущественно, поэтому ставим видео.
            stream: MediaKind::Video,
            // Диапазон уже проверен типом.
            timeline,
            // У текста нет материала, поэтому точка входа нулевая.
            source_start: Time::ZERO,
            // Текст идёт с обычной скоростью.
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }

    /// Подбирает размер букв нового титра под кадр проекта. Остальные клипы не меняются.
    pub fn with_text_fitted_to(mut self, frame: FrameSize) -> Self {
        self.text_presentation = self
            .text_presentation
            .map(|text| Box::new(text.fitted_to(frame)));
        self
    }

    /// Число в титре бежит к написанному `length` времени. В коротком клипе оно успевает к его середине.
    pub fn with_counting(mut self, length: Time) -> Result<Self, KeyframeError> {
        let half = Time::from_ticks(self.timeline.duration().ticks() / 2);
        if let Some(text) = self.text_presentation.take() {
            self.text_presentation = Some(Box::new(text.counting(length.min(half))?));
        }
        Ok(self)
    }

    /// Крупный титр почти во всю ширину кадра: его видно и из-за предмета.
    pub fn with_text_across(mut self, frame: FrameSize) -> Self {
        let ClipContent::Text { text } = &self.content else {
            return self;
        };
        let letters = text.chars().count();
        self.text_presentation = self
            .text_presentation
            .map(|text| Box::new(text.across(letters, frame)));
        self
    }

    // Описываем вручную введённый subtitle: диапазон живёт в клипе, а не в панели.
    pub fn subtitle(name: &str, text: &str, timeline: TimeRange) -> Self {
        Self::text_with_presentation(
            name,
            text,
            timeline,
            TextPresentation::subtitle(SubtitleOrigin::Manual),
        )
    }

    /// Субтитр, сделанный из речи: он знает, когда звучит каждое его слово.
    pub fn caption(text: &str, timeline: TimeRange, words: WordTimes) -> Self {
        let presentation = TextPresentation::subtitle(SubtitleOrigin::Automatic).with_words(words);
        Self::text_with_presentation("Caption", text, timeline, presentation)
    }

    /// Надевает готовый вид на новый титр.
    pub fn with_text_template(mut self, template: &crate::model::text::TextTemplate) -> Self {
        if let Some(text) = &mut self.text_presentation {
            text.wear(template);
        }
        self.motions = template.motions.clone();
        self
    }

    // Общая сборка текста: публичные named constructors выше не дают панели подменить origin.
    fn text_with_presentation(
        name: &str,
        text: &str,
        timeline: TimeRange,
        text_presentation: TextPresentation,
    ) -> Self {
        Self {
            name: name.to_string(),
            content: ClipContent::Text {
                text: text.to_string(),
            },
            text_presentation: Some(Box::new(text_presentation)),
            stream: MediaKind::Video,
            timeline,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }
}

// Клип: экземпляр содержимого на таймлайне плюс его внешний вид.
// Сравнение нужно проверкам: простая отрисовка не должна менять документ.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    // Устойчивый идентификатор: не меняется при разрезе, перемещении и сохранении.
    id: ClipId,
    // Человекочитаемая подпись клипа.
    name: String,
    // На что ссылается клип: медиаисточник или собственный текст.
    content: ClipContent,
    // Назначение и минимальный стиль text-клипа. Media не держит фиктивный текстовый стиль.
    text_presentation: Option<Box<TextPresentation>>,
    // Поток источника, который берёт клип: кадры или звук.
    stream: MediaKind,
    // Диапазон клипа на таймлайне.
    timeline: TimeRange,
    // Точка входа в содержимое.
    source_start: Time,
    /// Скорость, привязанная к моментам материала.
    speed: SpeedCurve,
    /// Как показывать и озвучивать необычную скорость.
    speed_rendering: SpeedRendering,
    /// Направление хода по материалу.
    motion: ClipMotion,
    /// Участвует ли клип в готовом монтаже.
    enabled: bool,
    /// Плавное появление и исчезновение.
    fades: ClipFades,
    /// Движения картинки без ключей.
    motions: ClipMotions,
    /// Держатся ли ключи появления и ухода за края клипа.
    ends: ClipEnds,
    /// Смазан ли клип, когда он движется по кадру.
    blur: ClipBlur,
    voice_care: VoiceCare,
    // Внешний вид клипа, который крутит инспектор.
    style: ClipStyle,
    // Анимируемые значения поверх постоянного style; время ключей всегда clip-local.
    keyframes: ClipKeyframes,
    // Сохранённые instances эффектов и фильтров в порядке применения.
    effects: EffectStack,
    /// Какая часть клипа видна; у слоя эффектов — где он действует.
    masks: MaskStack,
    /// Форма для других: на неё садятся частицы и за неё уходят. Самого клипа не режет.
    silhouette: MaskStack,
    /// Предмет, за которым клип едет.
    follow: Option<Follow>,
    /// Клип, вместе с которым этот едет, растёт и поворачивается.
    belonging: Option<Belonging>,
    /// За кем клип стоит в ряду или столбике.
    beside: Option<Beside>,
    /// Чьей картинкой клип вырезан.
    matte: Option<Matte>,
    /// Точки, приколотые к картинке. Пусто у всех, кому гнуться незачем.
    pins: Pins,
    /// Клип, повторённый много раз. `None` — он один.
    copies: Option<Copies>,
    /// Как клип участвует в физике. `None` — никак.
    physics: Option<Physics>,
    /// Новые цвета графики. Пусто у всех, кроме составных клипов.
    repaint: Repaint,
    /// Что эта копия графики поменяла у себя. Пусто у всех, кроме составных клипов.
    outside: OutsideChoices,
    /// Длина собственного содержимого, если копию графики растянули или сжали.
    content_length: Option<Time>,
    /// Как убирать тряску камеры. `None` — картинка остаётся как снята.
    steadiness: Option<Steadiness>,
    /// Своё место в других форматах кадра.
    frames: FramePlaces,
    // Связь с другими экземплярами того же материала.
    //
    // Связь — это явная метка группы, а не «сосед по дорожке»: видео и его звук лежат
    // на разных дорожках и всё равно обязаны двигаться вместе. Клип без связи —
    // обычный независимый клип.
    link: Option<LinkGroupId>,
}

// Реализация чтения клипа и его времени.
impl Clip {
    // Собираем клип по описанию и идентификатору, выданному документом.
    fn from_spec(ids: &mut IdAllocator, spec: ClipSpec) -> Self {
        let id = ids.clip();
        let motions = spec.motions.into_iter();
        let motions = motions
            .map(|kind| Motion::new(ids.motion(), kind))
            .collect();
        // Переносим поля описания в клип и даём ему нейтральный внешний вид.
        Self {
            // Идентификатор пришёл от владельца документа.
            id,
            // Подпись из описания.
            name: spec.name,
            // Содержимое из описания.
            content: spec.content,
            text_presentation: spec.text_presentation,
            // Поток источника.
            stream: spec.stream,
            // Диапазон на таймлайне из описания.
            timeline: spec.timeline,
            // Точка входа в содержимое.
            source_start: spec.source_start,
            speed: spec.speed.into(),
            speed_rendering: SpeedRendering::default(),
            motion: ClipMotion::Forward,
            enabled: true,
            ends: ClipEnds::default(),
            blur: ClipBlur::default(),
            fades: ClipFades::default(),
            motions: ClipMotions::new(motions),
            voice_care: VoiceCare::default(),
            // Без названного места новый клип встаёт посередине.
            style: spec.style.map_or_else(ClipStyle::default, |style| *style),
            // Без ключей style остаётся постоянным значением нового клипа.
            keyframes: ClipKeyframes::default(),
            // Новый клип не получает неявных эффектов.
            effects: EffectStack::default(),
            masks: MaskStack::default(),
            silhouette: MaskStack::default(),
            follow: None,
            belonging: None,
            beside: None,
            matte: None,
            pins: Pins::default(),
            copies: None,
            physics: spec.physics.map(|physics| *physics),
            repaint: Repaint::default(),
            outside: OutsideChoices::default(),
            content_length: None,
            steadiness: None,
            frames: FramePlaces::default(),
            // Новый клип ни с чем не связан: связь ставит отдельная команда.
            link: None,
        }
    }

    // Отдаём устойчивый идентификатор клипа.
    pub const fn id(&self) -> ClipId {
        // Возвращаем идентификатор, выданный документом.
        self.id
    }

    // Отдаём подпись клипа.
    pub fn name(&self) -> &str {
        // Возвращаем подпись как срез без копирования.
        &self.name
    }

    /// Подпись для человека: у титра это первая непустая строка его текста, а у копии графики — слова,
    /// которые в ней поменяли. Иначе десять плашек с именами звались бы одинаково.
    pub fn title(&self) -> &str {
        let words = match &self.content {
            ClipContent::Text { text } => Some(text.as_str()),
            ClipContent::Compound(_) => self.outside().and_then(OutsideChoices::own_words),
            ClipContent::Media(_)
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force => None,
        };
        let mut lines = words.into_iter().flat_map(str::lines).map(str::trim);
        lines.find(|line| !line.is_empty()).unwrap_or(&self.name)
    }

    // Отдаём содержимое клипа: медиаисточник или собственный текст.
    #[allow(dead_code)]
    // Разрешаем неиспользование: текстовую панель подключит шаг 17.
    pub fn content(&self) -> &ClipContent {
        // Возвращаем содержимое без копирования.
        &self.content
    }

    // Отдаём текстовые свойства только текстовому клипу.
    pub fn text_presentation(&self) -> Option<&TextPresentation> {
        self.text_presentation.as_deref()
    }

    // Отдаём упорядоченный стек effects и filters только для чтения.
    pub const fn effects(&self) -> &EffectStack {
        &self.effects
    }

    // Отдаём поток источника, который берёт клип.
    pub const fn stream(&self) -> MediaKind {
        // Поток выбирается описанием: он же определяет вид материала.
        self.stream
    }

    // Отдаём источник, на который ссылается клип, если он медийный.
    pub fn media_source(&self) -> Option<MediaId> {
        // Различаем два вида содержимого честно, без признака «похоже на файл».
        match &self.content {
            // Медиаклип помнит, из какого источника взят материал.
            ClipContent::Media(source) => Some(*source),
            // Текстовый клип источника не имеет.
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force
            | ClipContent::Compound(_) => None,
        }
    }

    // Отдаём диапазон клипа на таймлайне.
    pub const fn timeline(&self) -> TimeRange {
        // Возвращаем полуоткрытый интервал клипа.
        self.timeline
    }

    // Отдаём начало клипа на таймлайне.
    pub const fn start(&self) -> Time {
        // Начало хранится в диапазоне клипа.
        self.timeline.start()
    }

    // Отдаём конец клипа на таймлайне: сам конец в клип не входит.
    pub const fn end(&self) -> Time {
        // Конец хранится в диапазоне клипа.
        self.timeline.end()
    }

    // Считаем длительность клипа на таймлайне.
    pub const fn duration(&self) -> Time {
        // Длительность положительна по построению диапазона.
        self.timeline.duration()
    }

    // Отдаём точку входа в содержимое.
    pub const fn source_start(&self) -> Time {
        // Возвращаем сохранённую точку входа.
        self.source_start
    }

    pub const fn speed(&self) -> &SpeedCurve {
        &self.speed
    }

    /// Берёт ли клип звук прямо из файла: только такой голос можно выровнять.
    pub fn has_own_voice(&self) -> bool {
        self.stream == MediaKind::Audio && matches!(self.content, ClipContent::Media(_))
    }

    pub const fn voice_care(&self) -> VoiceCare {
        self.voice_care
    }

    pub const fn speed_rendering(&self) -> SpeedRendering {
        self.speed_rendering
    }

    // Отдаём внешний вид клипа.
    pub const fn style(&self) -> &ClipStyle {
        // Возвращаем стиль без копирования.
        &self.style
    }

    // Отдаём keyframe-дорожки без выдачи доступа на запись внутреннего документа.
    pub const fn keyframes(&self) -> &ClipKeyframes {
        &self.keyframes
    }

    // Вычисляем style в абсолютном времени проекта через единственный доменный evaluator.
    // Время вне клипа намеренно ограничивается его ближайшей границей: UI может показать
    // значение на правой границе при split/trim, хотя preview её по half-open range не рисует.
    pub fn evaluated_style_at(&self, at: Time) -> ClipStyle {
        self.keyframes
            .evaluate_style(&self.style, self.local_time(at))
    }

    // Отдаём связь клипа с другими экземплярами того же материала.
    pub const fn link(&self) -> Option<LinkGroupId> {
        // Клип без связи ведёт себя как независимый клип.
        self.link
    }

    // Ставим клипу метку связи: значение выдаёт владелец документа, а не вызывающий код.
    pub(super) fn set_link(&mut self, link: Option<LinkGroupId>) {
        // Запоминаем метку группы целиком: проверку «кто с кем» держит команда связи.
        self.link = link;
    }
}

// Ошибка команды монтажа с причиной, которую UI может обработать без догадок.
// Причины не сливаются в один общий отказ: интерфейсу важно их различать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOpError {
    // Дорожки с таким идентификатором больше нет.
    TrackNotFound,
    // Клипа с таким идентификатором больше нет.
    ClipNotFound,
    // Нечего копировать или вставлять: пустой фрагмент не является монтажной операцией.
    ClipboardEmpty,
    /// У скопированного клипа нет правок картинки.
    NoEffectsCopied,
    // Вставляемый фрагмент выходит за представимый диапазон времени проекта.
    TimelineOutOfRange,
    // Заблокированную дорожку нельзя менять командами таймлайна.
    TrackLocked,
    // Клип ссылается на источник, которого нет в документе.
    MediaSourceNotFound,
    // Клип забирает из источника больше, чем в нём есть.
    SourceRangeExceedsMedia,
    // Точка входа в источник отрицательная.
    NegativeSourceStart,
    // Точка разреза стоит на границе клипа или вне его.
    SplitPointOutsideClip,
    // Клип не подходит дорожке по виду содержимого: видео не встаёт на звуковую дорожку.
    TrackKindMismatch,
    // Клип берёт у источника поток, которого в источнике нет.
    //
    // Источник может нести кадры и звук сразу, а может только что-то одно: клип обязан
    // выбирать существующий поток, иначе он ссылался бы на несуществующий материал.
    StreamNotInSource,
    // Место на главной дорожке занято другим клипом: наложение там не описывает монтаж.
    //
    // Оверлейных дорожек это не касается: там наложение — смысл слоя. Причина называет
    // мешающий клип, чтобы интерфейс мог объяснить конфликт точнее, чем словом «занято».
    SpotTaken {
        // Клип, который уже занимает это место.
        by: ClipId,
    },
    // Граница обрезки стоит вне клипа или оставляет от него пустую часть.
    TrimPointOutsideClip,
    /// Составного клипа с таким номером в проекте нет.
    CompoundNotFound,
    /// Такого вида у графики нет.
    LookNotFound,
    /// Такого формата кадра в проекте нет.
    FormatNotFound,
    /// В одном из видов эти клипы другие: в новой графике их значения пропали бы.
    LooksDiffer,
    /// Такой ручки графика наружу не показывает, или вынести её нельзя.
    OutsideKnobNotFound,
    /// Составной клип оказался бы внутри самого себя.
    CompoundIntoItself,
    /// Действие относится к составному клипу, а выбран другой.
    CompoundExpected,
    /// Развернуть можно только клип с обычной скоростью и направлением.
    CompoundRetimed,
    /// С такой скоростью от клипа не осталось бы и кадра.
    TooShortForSpeed,
    // Клип не может начинаться раньше нуля: документ не знает отрицательного времени.
    NegativeTimelineStart,
    // Связывать один клип не с чем: связь существует между экземплярами одного материала.
    LinkNeedsTwoClips,
    // Связь внутри одной дорожки не описывает пару видео и звука и мешала бы сдвигу группы.
    LinkSameTrack,
    /// Под указанной точкой дорожки нет пустого места между клипами.
    NoGapHere,
    /// После этого клипа ничего не вырезано: возвращать нечего.
    NothingCutHere,
    /// В выделенном отрезке времени нечего вырезать.
    NothingInRange,
    /// Клипы не стоят встык: общей склейки у них нет.
    ClipsNotAdjacent,
    /// У клипа нет материала, который можно сдвинуть: титр, фото или стоп-кадр.
    NothingToSlip,
    /// Точная подрезка упёрлась: кончился материал или место.
    NoRoomToTrim,
    // Скорости связанных клипов разные: один сдвиг на таймлайне означал бы разный сдвиг материала.
    LinkedTrimUnsupported,
    // Связанный клип лежит на заблокированной дорожке: правка развела бы пару молча.
    LinkedTrackLocked,
    // Команда текста адресована медиаклипу, у которого нет собственного текста проекта.
    TextContentExpected,
    // Правят фигуру, а клип показывает не её.
    ShapeExpected,
    /// Прямоугольнику неоткуда взять концы линии, а линии — ширину и высоту.
    ShapeUnrelated,
    /// Клип не может принадлежать этому: у того нет места в кадре либо он сам принадлежит этому клипу.
    ParentRejected,
    /// Этой картинкой клип не вырезать: у неё нет своей картинки или вышел бы круг.
    MatteRejected,
    /// Приколоть нечего, такой булавки нет или их уже слишком много.
    PinRejected,
    /// Повторять нечего: своей картинки у клипа нет.
    CopiesRejected,
    /// Такому клипу физика не подходит.
    PhysicsRejected,
    /// По этому клипу копии не поставить: он не фигура.
    GuideRejected,
    /// Зон у копий уже столько, сколько видеокарта успевает спросить.
    TooManyZones,
    /// У клипа нет частиц.
    NoParticles,
    /// Из этого клипа частицам лететь неоткуда, или он не годится им в картинки.
    ParticleClipRejected,
    TooManyForces,
    /// Среди выбранного нет ничего, что видно в кадре.
    NothingToGroup,
    /// Действие относится к группе, а выбран другой клип.
    GroupExpected,
    /// Правка титра не подходит к его тексту.
    Text(TextEditError),
    /// Под слоем нет ничего, что он мог бы изменить.
    NothingBeneathLayer,
    /// Главная дорожка — самая нижняя: слою под ней менять нечего.
    LayerOnMainTrack,
    // Команда эффекта адресована клипу, который не имеет visual content для этого тестового provider.
    EffectUnsupportedForClip,
    // В стеке этого клипа больше нет instance с указанным устойчивым идентификатором.
    /// Маски с таким номером больше нет.
    MaskNotFound,
    MotionNotFound,
    /// Движение клипу не подходит: у звука нет картинки, у слоя — места в кадре.
    MotionRejected,
    /// Эта ручка не может вести ту: значения разного вида, или она сама идёт за ней.
    LeadRejected,
    /// В формуле ошибка, её ссылка пропала или сама зависит от этой ручки.
    FormulaRejected,
    /// Отслеженного предмета с таким номером больше нет.
    ObjectNotFound,
    /// В таблице нет ни одного числа, по которому можно рисовать.
    ChartHasNoNumbers,
    /// Таблицы с таким номером больше нет.
    TableNotFound,
    /// Таблица идёт за файлом: правку руками он затёр бы.
    TableFollowsFile,
    /// Больше ячеек таблица не вмещает.
    TableFull,
    /// Такой клип или маска за этим предметом ехать не могут.
    FollowRejected,
    /// Маска ограничивает картинку, а у клипа только звук.
    MaskTargetMismatch,
    /// Из таких точек контур не построить.
    MaskShapeRejected,
    EffectNotFound {
        effect: EffectId,
    },
    // Позиция перестановки ссылается на отсутствующий instance того же стека.
    EffectPlacementNotFound {
        effect: EffectId,
    },
    /// Папки правок с таким номером больше нет.
    EffectFolderNotFound,
    // Переход с таким устойчивым идентификатором не принадлежит проекту.
    TransitionNotFound {
        transition: TransitionId,
    },
    // Пара клипов перехода не образует конкретную соседнюю границу на одной дорожке.
    TransitionBoundaryInvalid,
    /// На этом месте уже стоит переход.
    TransitionPlaceTaken,
    // Этот эффект меняет один клип, а не соединяет два.
    TransitionKindInvalid,
    // Длительность перехода пуста, отрицательна или длиннее материала по обе стороны границы.
    TransitionDurationUnavailable,
    // Keyframe-команда нарушила инвариант выбранной дорожки.
    Keyframe(KeyframeError),
}

// Дорожка: заголовок слева плюс список клипов справа.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    // Устойчивый идентификатор дорожки.
    id: TrackId,
    // Тип дорожки определяет высоту и цвет.
    kind: TrackKind,
    // Подпись дорожки, например "V1" или "A1".
    name: String,
    // Клипы в порядке возрастания начала на таймлайне.
    clips: Vec<Clip>,
    // Ленивый индекс сбрасывается владельцем при изменении состава или геометрии клипов.
    clip_intervals: clip_intervals::ClipIntervals,
    // Видна ли дорожка (глаз в заголовке).
    visible: bool,
    // Заблокирована ли дорожка (замок в заголовке).
    locked: bool,
    // Приглушена ли дорожка (только для аудио).
    muted: bool,
    /// Громкость, баланс и соло. У дорожек без звука всегда обычные.
    mix: TrackMix,
    effects: EffectStack,
}

// Реализация создания и чтения дорожки.
impl Track {
    /// Одинаковы ли дорожки во всём, кроме клипов.
    fn is_set_like(&self, other: &Self) -> bool {
        self.id == other.id
            && self.kind == other.kind
            && self.name == other.name
            && self.visible == other.visible
            && self.locked == other.locked
            && self.muted == other.muted
            && self.mix == other.mix
            && self.effects == other.effects
    }

    // Создаём пустую дорожку заданного типа и имени.
    fn new(id: TrackId, kind: TrackKind, name: &str) -> Self {
        // Собираем структуру с пустым списком клипов.
        Self {
            // Идентификатор пришёл от владельца документа.
            id,
            // Сохраняем тип дорожки.
            kind,
            // Копируем имя в owned-строку.
            name: name.to_string(),
            // Начинаем с пустого списка клипов.
            clips: Vec::new(),
            // Пустая дорожка не выделяет память под поиск интервалов заранее.
            clip_intervals: clip_intervals::ClipIntervals::default(),
            // Новая дорожка видима по умолчанию.
            visible: true,
            // Новая дорожка не заблокирована.
            locked: false,
            // Новая дорожка не приглушена.
            muted: false,
            effects: EffectStack::default(),
            mix: TrackMix::default(),
        }
    }

    // Отдаём устойчивый идентификатор дорожки.
    pub const fn id(&self) -> TrackId {
        // Возвращаем идентификатор, выданный документом.
        self.id
    }

    // Отдаём тип дорожки.
    pub const fn kind(&self) -> TrackKind {
        // Возвращаем тип, определяющий высоту и цвет дорожки.
        self.kind
    }

    // Отдаём подпись дорожки.
    pub fn name(&self) -> &str {
        // Возвращаем подпись без копирования.
        &self.name
    }

    // Отдаём клипы дорожки в порядке времени.
    pub fn clips(&self) -> &[Clip] {
        // Возвращаем срез клипов без копирования.
        &self.clips
    }

    // Находим клип дорожки по устойчивому идентификатору.
    pub fn clip(&self, clip_id: ClipId) -> Option<&Clip> {
        // Ищем клип по идентификатору, а не по позиции в списке.
        self.clips.iter().find(|clip| clip.id() == clip_id)
    }

    // Проверяем, узкая ли это дорожка (текст или эффект).
    pub fn is_narrow(&self) -> bool {
        // Текстовые дорожки компактнее видео и аудио.
        self.kind == TrackKind::Text || self.holds_only_layers()
    }

    // Отдаём признак видимости дорожки.
    pub const fn visible(&self) -> bool {
        // Возвращаем флаг глаза в заголовке.
        self.visible
    }

    // Отдаём признак блокировки дорожки.
    pub const fn locked(&self) -> bool {
        // Возвращаем флаг замка в заголовке.
        self.locked
    }

    // Отдаём признак приглушения дорожки.
    pub const fn muted(&self) -> bool {
        // Возвращаем флаг динамика в заголовке.
        self.muted
    }

    pub const fn mix(&self) -> TrackMix {
        self.mix
    }

    /// Молчат ли клипы дорожки среди соседей `tracks`: она выключена сама или слышно только
    /// соло других. Слои эффектов соло не выключает: они меняют и тот звук, который слушают.
    pub fn is_silenced_among(&self, tracks: &[Self]) -> bool {
        self.muted || (!self.mix.solo && tracks.iter().any(|track| track.mix.solo))
    }

    /// Влияет ли дорожка на общий звук: её клипы слышны или её слои меняют чужие.
    pub fn shapes_sound_among(&self, tracks: &[Self]) -> bool {
        !self.is_silenced_among(tracks) || (!self.muted && self.holds_only_layers())
    }
}

// Проект: весь документ монтажа — настройки, источники, дорожки, маркеры и счётчик идентификаторов.
#[derive(Debug, Clone)]
pub struct Project {
    // Настройки размера кадра, частоты кадров и звука.
    settings: ProjectSettings,
    // Реестр медиаисточников: клипы ссылаются на них по идентификатору.
    media: MediaLibrary,
    // Дорожки в порядке отображения сверху вниз.
    tracks: Vec<Track>,
    // Маркеры линейки в порядке времени: они принадлежат проекту, а не дорожке.
    markers: Vec<Marker>,
    // Переходы между конкретными клипами. Они не живут у дорожки и не адресуются позицией.
    transitions: Vec<Transition>,
    /// Составные клипы и закрытые монтажи; дорожки, маркеры и переходы выше — открытый.
    compounds: compound::Compounds,
    /// Другие форматы того же монтажа.
    formats: frames::Formats,
    speech_fixes: SpeechFixes,
    /// Предметы, отслеженные в файлах проекта.
    objects: TrackedObjects,
    /// Таблицы, по которым рисуют диаграммы и делают ролики.
    tables: Tables,
    /// Готовые ответы стабилизации. В файл не идут и при сравнении документов не считаются.
    steady_pictures: SteadyPictures,
    /// Что услышано в файлах. Тоже не часть документа.
    heard: HeardSounds,
    /// Где сейчас тела открытого монтажа. Тоже не часть документа.
    bodies: BodyBoard,
    // Выдача идентификаторов живёт в документе: значения не повторяются после сохранения.
    ids: IdAllocator,
}

/// Документы равны, когда равно всё их содержимое. Какой монтаж открыт — это взгляд на документ:
/// вход в составной клип не делает проект изменённым.
impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.media == other.media
            && self.ids == other.ids
            && self.speech_fixes == other.speech_fixes
            && self.objects == other.objects
            && self.tables == other.tables
            && self.formats == other.formats
            && self.same_montages(other)
    }
}

/// Возврат номеров, взятых несостоявшейся правкой.
impl Project {
    pub(crate) fn id_checkpoint(&self) -> IdAllocator {
        self.ids.clone()
    }

    /// Только когда правка ничего не изменила: номер, который уже носит объект, вернуть нельзя.
    pub(crate) fn return_ids(&mut self, checkpoint: IdAllocator) {
        self.ids = checkpoint;
    }
}

// Реализация чтения документа: владелец документа отдаёт данные наружу только так.
impl Project {
    // Создаём пустой документ с настройками проекта.
    pub fn new(settings: ProjectSettings) -> Self {
        // Собираем документ без дорожек и источников, но со счётчиком идентификаторов.
        Self {
            // Настройки пришли от вызывающего кода.
            settings,
            // Реестр источников пуст.
            media: MediaLibrary::default(),
            // Дорожек в новом документе нет.
            tracks: Vec::new(),
            // Маркеров в новом документе нет.
            markers: Vec::new(),
            transitions: Vec::new(),
            compounds: compound::Compounds::default(),
            formats: frames::Formats::default(),
            speech_fixes: SpeechFixes::default(),
            objects: TrackedObjects::default(),
            tables: Tables::default(),
            steady_pictures: SteadyPictures::default(),
            heard: HeardSounds::default(),
            bodies: BodyBoard::default(),
            // Счётчик начинает выдачу с первого значения.
            ids: IdAllocator::default(),
        }
    }

    // Отдаём дорожки в порядке отображения.
    pub fn tracks(&self) -> &[Track] {
        // Возвращаем срез дорожек без копирования.
        &self.tracks
    }

    // Отдаём маркеры линейки в порядке времени.
    pub fn markers(&self) -> &[Marker] {
        // Возвращаем срез маркеров без копирования.
        &self.markers
    }

    // Отдаём переходы документа: панели не могут заменить список напрямую.
    pub fn transitions(&self) -> &[Transition] {
        &self.transitions
    }

    // Находим клип по идентификатору: адресация не зависит от позиции в списках.
    pub fn clip(&self, clip_id: ClipId) -> Option<&Clip> {
        // Ищем клип по всем дорожкам документа.
        self.tracks.iter().find_map(|track| track.clip(clip_id))
    }

    // Считаем общее число клипов во всех дорожках.
    pub fn clip_count(&self) -> usize {
        // Суммируем длины списков клипов по дорожкам.
        self.tracks.iter().map(|track| track.clips.len()).sum()
    }

    // Считаем длительность последовательности.
    //
    // Политика одна и описана явно: длительность проекта — это максимум конца клипа
    // по ВСЕМ дорожкам. Видео, звук и титры учитываются одинаково, пустой проект
    // имеет нулевую длительность, а «главным» не назначается первый видеоклип.
    // Маркеры длительность не удлиняют: маркер — это пометка, а не содержимое.
    pub fn content_duration(&self) -> Time {
        // Собираем концы всех клипов всех дорожек и берём максимум.
        self.tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .map(Clip::end)
            .max()
            // Пустой документ не имеет длительности содержимого.
            .unwrap_or(Time::ZERO)
    }

    /// Время кадра, который видно при курсоре `at`. Конец монтажа кадра не имеет, и там
    /// показан последний.
    pub fn shown_time(&self, at: Time) -> Time {
        let duration = self.content_duration();
        if at < duration || duration <= Time::ZERO {
            return at;
        }
        let rate = self.settings().frame_rate();
        let last_tick = Time::from_ticks(duration.ticks() - 1);
        rate.frame_start_at(last_tick)
    }

    /// Место правки «под курсором»: начало кадра, который виден на экране.
    ///
    /// Пауза застаёт курсор посреди кадра, и разрез там отдал бы видимый кадр левой части.
    /// Если внутри этого кадра стоит край клипа, правка идёт по нему.
    pub fn edit_point(&self, at: Time) -> Time {
        let frame = self.settings().frame_rate().frame_start_at(at);
        self.tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .flat_map(|clip| [clip.start(), clip.end()])
            .filter(|edge| *edge <= at)
            .fold(frame, Time::max)
    }

    // Находим медиаисточник по идентификатору.
    pub fn media_source(&self, source_id: MediaId) -> Option<&MediaSource> {
        // Источник нужен проверкам совместимости: вид дорожки обязан совпадать с материалом.
        self.media.get(source_id)
    }

    // Отдаём все медиаисточники документа.
    pub fn media_sources(&self) -> &[MediaSource] {
        // Файл проекта сохраняет источники списком: порядок добавления сохраняется.
        self.media.sources()
    }
}
