//! Схема файла проекта.
//! Это отдельные типы, а не сама модель документа: модель остаётся без знания о сериализации,
//! а формат можно менять вместе с версией файла, не трогая инварианты документа.
//! Имена полей и их смысл — это контракт файла: их читает версия 1.

// Импортируем вывод и разбор: схему читает и пишет serde.
use super::belonging::{BelongingFile, BesideFile, MatteFile};
use super::detail::DetailCareFile;
use super::drawings::{DrawingFileFile, OriginFile, PieceFile};
use super::keyframes::{AnimatedParameterFile, LegacyKeyframesFile, PathKeyFile, RepeatFile};
use super::knobs::{KnobValueFile, KnobValuesFile};
use super::labels::LabelsFile;
use super::leads::LeadFile;
use super::masks::MaskFile;
use super::motions::MotionFile;
use super::music::{InstrumentFile, MusicFile, PatternFile, PerformanceFile};
use super::numbers::Number;
use super::outside::{OutsideChoicesFile, OutsideKnobFile};
use super::speed::{SpeedPointFile, SpeedRenderingFile};
use super::steadiness::SteadinessFile;
use super::tables::TableEntryFile;
use super::text::{TextDesignFile, TextPartFile, WordTimeFile};
use super::tracking::{FollowFile, TrackedObjectFile};
use super::variants::VariantsFile;
use super::view::{PreviewQualityFile, ViewFile};
use super::{label::CopyLabel, marks::WorkMarks};
use crate::model::motion_blur::MotionBlur;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Имя формата в файле: по нему мы отличаем наш файл от чужого.
pub const FORMAT_NAME: &str = "fasticreator-project";
// Прежние подписи принимаются только при чтении: переименование не теряет проекты.
pub const FORMER_FORMAT_NAMES: [&str; 2] = ["fasticut-project", "opencut-project"];
/// Версия, с которой пишется каждый файл; прочесть можно её и все прежние. Растёт, когда прежний
/// редактор не прочёл бы новый файл или молча потерял бы его часть.
pub const FORMAT_VERSION: u32 = 54;
// Расширение файла проекта.
pub const FILE_EXTENSION: &str = "fcreator";
// Прежние расширения остаются в фильтре открытия, новые файлы предлагаются только как .fcreator.
pub const FORMER_FILE_EXTENSIONS: [&str; 2] = ["fcut", "ocut"];
// Имя файла, которое предлагается для проекта без имени.
pub const DEFAULT_FILE_NAME: &str = "Untitled.fcreator";

// Шапка файла: читается отдельно от тела, чтобы версия проверялась раньше разбора проекта.
// Поля шапки читаются с значением по умолчанию: чужой или неполный файл должен получить
// понятную причину отказа («чужой формат», «нет версии»), а не отказ разбора поля.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHeader {
    // Имя формата: чужой файл должен быть узнан, а не разобран наугад.
    #[serde(default)]
    pub format: String,
    // Версия формата: по ней решается, умеет ли приложение читать такой файл.
    #[serde(default)]
    pub version: u32,
}

// Конверт файла: шапка и описание проекта целиком.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEnvelope {
    // Имя формата: повторяет шапку, чтобы файл читался и одним разбором.
    pub format: String,
    // Версия формата.
    pub version: u32,
    /// Личность проекта: она лежит рядом с документом и в него не входит.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<IdentityFile>,
    /// Как окно смотрело на проект. Обычный вид не записывается.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewFile>,
    /// Какая работа сюда вошла. Лежит раньше самого проекта: её узнают, не читая всего файла.
    #[serde(default, skip_serializing_if = "WorkMarks::is_empty")]
    pub marks: WorkMarks,
    /// Это копия работы, а не дом проекта. Лежит там же и по той же причине.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<CopyLabel>,
    // Описание документа.
    pub project: ProjectFile,
    /// Рабочие ветки. Их нет — нет и записи.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variants: Option<VariantsFile>,
    /// Прежние файлы проекта, рядом с которыми осталась его посчитанная физика: проект сохранили под другим именем, а довезти её не успели.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub physics_left_at: Vec<String>,
}

/// Кто этот проект и от кого он отделился.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentityFile {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<String>,
}

// Настройки проекта в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsFile {
    // Размер кадра проекта.
    pub frame_size: FrameSizeFile,
    /// Кадр, которым меряют материал, если он другой. Так бывает у проекта, отданного на экспорт в другом
    /// формате.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_frame: Option<FrameSizeFile>,
    // Частота кадров проекта точной дробью.
    pub frame_rate: FrameRateFile,
    // Параметры звука проекта.
    pub audio: AudioFile,
    /// Качество просмотра до версии 51: теперь оно лежит рядом с документом, в [`FileEnvelope::view`]. Читается, но не
    /// пишется.
    #[serde(default, skip_serializing)]
    pub preview_quality: Option<PreviewQualityFile>,
    /// У каких клипов ключи держатся за края.
    #[serde(default, skip_serializing_if = "is_default")]
    pub keep_ends: KeepEndsFile,
    /// Смаз движения. Обычный не записывается.
    #[serde(default, skip_serializing_if = "is_default")]
    pub motion_blur: MotionBlurFile,
}

// Размер кадра проекта в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameSizeFile {
    // Ширина кадра в пикселях.
    pub width: u32,
    // Высота кадра в пикселях.
    pub height: u32,
}

// Частота кадров проекта в файле: числитель и знаменатель без округления.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameRateFile {
    // Числитель частоты кадров.
    pub numerator: u32,
    // Знаменатель частоты кадров.
    pub denominator: u32,
}

// Параметры звука проекта в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioFile {
    // Частота дискретизации в герцах.
    pub sample_rate_hz: u32,
    // Число каналов звука.
    pub channels: u16,
    /// Общая громкость проекта в децибелах.
    #[serde(default, skip_serializing_if = "is_default")]
    pub master_db: f64,
    /// Потолок пиков в децибелах.
    #[serde(default, skip_serializing_if = "is_default")]
    pub ceiling_db: f64,
}

/// У каких клипов ключи появления и ухода держатся за края.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepEndsFile {
    #[default]
    Graphics,
    Everything,
    Nothing,
}

/// Смаз движения во всём проекте. Числа за пределами встают на ближайший предел.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionBlurFile {
    pub enabled: bool,
    /// Угол затвора в градусах.
    pub shutter: u16,
    /// Сколько самое большее мест клипа складывать в один кадр. Больше — глаже след очень быстрого
    /// движения и дольше кадр. В окне этой ручки нет.
    pub samples: u16,
}

impl Default for MotionBlurFile {
    fn default() -> Self {
        MotionBlur::default().into()
    }
}

impl From<MotionBlur> for MotionBlurFile {
    fn from(blur: MotionBlur) -> Self {
        Self {
            enabled: blur.enabled,
            shutter: blur.angle.degrees(),
            samples: blur.samples.count(),
        }
    }
}

/// Смаз одного клипа, если он не как в проекте.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipBlurFile {
    Off,
    /// Свой угол затвора в градусах.
    Shutter(u16),
}

/// Держатся ли за края ключи одного клипа, если он не как все.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipEndsFile {
    Loose,
    Auto,
    Placed {
        entrance_ticks: i64,
        exit_ticks: i64,
    },
}

/// Сколько длятся появление и уход.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct EndLengthsFile {
    pub entrance_ticks: i64,
    pub exit_ticks: i64,
}

/// Булавки клипа.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PinsFile {
    /// Место каждой на несогнутой картинке, в точках клипа, по номеру булавки.
    pub rests: BTreeMap<u64, [f32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: LabelsFile,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: KnobValuesFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

/// Частицы клипа.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParticlesFile {
    /// Набор, из которого они взяты.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Клипы, с которых они летят.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<ParticlePictureFile>,
    /// На кого садятся и за кого уходят.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lands_on: Vec<Number>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub behind: Vec<Number>,
    /// Номера сил; сами силы лежат среди ручек.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forces: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub force_labels: LabelsFile,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: KnobValuesFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
    /// Ключи частей, которые отрезали слева.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<PastSpanFile>,
}

/// Чем нарисована каждая частица, когда картинка у неё своя.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParticlePictureFile {
    Media(Number),
    Clips(Vec<Number>),
}

/// Ключи клипа до одного из разрезов.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PastSpanFile {
    /// На сколько тогдашнее начало клипа раньше нынешнего.
    pub before_ticks: i64,
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

/// Физика клипа. Запись есть, даже если все ручки заводские: само участие включено.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PhysicsFile {
    /// Файл, который звучит при ударе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Number>,
    /// С какого тика от начала клипа падение лежит на ключах.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_keys_from_ticks: Option<i64>,
    /// Клипы, названные в «Collides with».
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<Number>,
    /// За что держатся концы верёвки и шарнир: номер конца — запись.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grips: BTreeMap<usize, GripFile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: KnobValuesFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

/// Клип, за который держатся, и точка на нём.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GripFile {
    pub pieces: Vec<Number>,
    pub spot: [f32; 2],
}

/// Копии клипа. Запись есть, даже если все ручки заводские: сами копии включены.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CopiesFile {
    /// Клипы с фигурой, по которой копии стоят.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guide: Vec<Number>,
    /// Номера зон; сами зоны лежат среди ручек.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zone_labels: LabelsFile,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: KnobValuesFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

/// Какими цветами клип красит свою графику.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepaintFile {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: KnobValuesFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

impl RepaintFile {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.animation.is_empty()
    }
}

// Медиаисточник в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceFile {
    // Устойчивый идентификатор источника.
    pub id: Number,
    // Имя источника для библиотеки.
    pub name: String,
    // Вид содержимого: видео или звук. Для источника с двумя потоками это основной вид.
    pub kind: MediaKindFile,
    // Потоки материала: один файл может нести и кадры, и звук.
    #[serde(default)]
    pub streams: Option<MediaStreamsFile>,
    // Полная длительность материала в тиках.
    pub duration_ticks: i64,
    // Геометрия видеопотока, если разбор её подтвердил; отсутствие совместимо со старым файлом.
    #[serde(default)]
    pub frame_size: Option<FrameSizeFile>,
    /// Частота кадров видео; в старых файлах её нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRateFile>,
    /// Неподвижная картинка: её клипы не ограничены длительностью источника.
    #[serde(default, skip_serializing_if = "is_default")]
    pub still: bool,
    /// Имя профиля цвета. Нет записи — картинка по отметкам самого файла.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_profile: Option<String>,
    /// Общие правки файла: их получает каждый его новый клип.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<EffectFile>,
    // Путь к файлу материала. Отсутствие пути — это тоже состояние документа.
    pub path: Option<String>,
    /// Примета содержимого: по ней видно, что под прежним именем лежит уже другой файл. В старых проектах её нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Каким содержимое увидели впервые, если с тех пор оно стало другим. `other` — каким, уже не узнать.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_content: Option<String>,
}

// Потоки материала в файле.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MediaStreamsFile {
    // Есть ли в материале видеопоток.
    pub video: bool,
    // Есть ли в материале звуковой поток.
    pub audio: bool,
}

// Вид содержимого источника в файле.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
// Записываем вид строчными именами: файл читается глазами.
#[serde(rename_all = "lowercase")]
pub enum MediaKindFile {
    // Видеоматериал.
    Video,
    // Звуковой материал.
    Audio,
}

// Дорожка в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackFile {
    // Устойчивый идентификатор дорожки.
    pub id: Number,
    // Вид дорожки.
    pub kind: TrackKindFile,
    // Подпись дорожки в заголовке.
    pub name: String,
    // Видимость дорожки на холсте.
    pub visible: bool,
    // Запрет правок клипов дорожки.
    pub locked: bool,
    // Приглушение звука дорожки.
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub solo: bool,
    /// Громкость в децибелах; нижний край шкалы — тишина.
    #[serde(default, skip_serializing_if = "is_default")]
    pub volume_db: f64,
    /// Сдвиг между каналами: от −100 (левый) до 100 (правый).
    #[serde(default, skip_serializing_if = "is_default")]
    pub balance: f64,
    /// Чем занята дорожка; без поля программа догадывается сама.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SoundRoleFile>,
    /// На сколько децибел дорожка убавляется под речь.
    #[serde(default, skip_serializing_if = "is_default")]
    pub ducking_db: f64,
    /// Эффекты на всю дорожку.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectFile>,
    // Клипы дорожки. Порядок в файле не обязателен: дорожка держит порядок по времени.
    pub clips: Vec<ClipFile>,
}

// Вид дорожки в файле.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
// Записываем вид строчными именами.
#[serde(rename_all = "lowercase")]
pub enum TrackKindFile {
    // Основная видеодорожка.
    Video,
    // Дорожка подписей.
    Text,
    // Звуковая дорожка.
    Audio,
}

/// Чем занята звуковая дорожка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundRoleFile {
    Voice,
    Music,
    Effects,
}

// Клип в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipFile {
    // Устойчивый идентификатор клипа.
    pub id: Number,
    // Подпись клипа.
    pub name: String,
    // Содержимое: ссылка на источник или собственный текст проекта.
    pub content: ClipContentFile,
    // Назначение и минимальный стиль text-клипа. Отсутствие поля восстанавливает legacy title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_presentation: Option<TextPresentationFile>,
    // Поток источника, который берёт клип: кадры или звук.
    //
    // Поле добавлено после версии 1: старый файл его не знает, и это нормально —
    // поток выводится из вида источника. У текстового клипа ключ не пишется вовсе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<MediaKindFile>,
    // Диапазон клипа на таймлайне.
    pub timeline: RangeFile,
    // Точка входа в материал источника в тиках.
    pub source_start_ticks: i64,
    // Скорость клипа точной дробью; при точках — скорость до первой из них.
    pub speed: RationalFile,
    /// Точки, после которых скорость меняется.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed_points: Vec<SpeedPointFile>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub speed_rendering: SpeedRenderingFile,
    // Три свойства ниже пишутся, только когда отличаются от обычных: файлы прежних версий
    // читаются без них.
    #[serde(default, skip_serializing_if = "is_default")]
    pub motion: ClipMotionFile,
    #[serde(default, skip_serializing_if = "is_default")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fades: FadesFile,
    /// Появление, уход и то, что клип делает на экране.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionFile>,
    /// Насколько выровнен голос, в процентах.
    #[serde(default, skip_serializing_if = "is_default")]
    pub voice_evenness: f32,
    /// Насколько голос очищен от шума, в процентах.
    #[serde(default, skip_serializing_if = "is_default")]
    pub voice_cleaning: f32,
    // Свойства клипа из инспектора.
    pub style: StyleFile,
    /// Анимация вида: только те свойства, у которых есть ключи.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile>,
    /// Путь клипа по кадру.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathKeyFile>,
    /// Повтор пути после последнего ключа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_repeat: Option<RepeatFile>,
    /// Кто ведёт место клипа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_link: Option<LeadFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<ClipEndsFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<ClipBlurFile>,
    /// Ключи прежних версий: читаются, но больше не пишутся.
    #[serde(default, skip_serializing)]
    pub keyframes: LegacyKeyframesFile,
    // Упорядоченные instances effects/filters. Старый файл получает пустой stack.
    #[serde(default)]
    pub effects: Vec<EffectFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect_folders: Vec<EffectFolderFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<MaskFile>,
    /// Форма клипа для других.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silhouette: Vec<MaskFile>,
    /// Предмет, за которым клип едет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowFile>,
    /// Клип, вместе с которым этот едет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub belongs_to: Option<BelongingFile>,
    /// Клип, за которым этот стоит.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<BesideFile>,
    /// Клип, картинкой которого вырезан этот.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte: Option<MatteFile>,
    /// Булавки, за которыми картинка гнётся.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<PinsFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<CopiesFile>,
    /// Участие клипа в физике.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<PhysicsFile>,
    /// Новые цвета графики.
    #[serde(default, skip_serializing_if = "RepaintFile::is_empty")]
    pub repaint: RepaintFile,
    /// Что копия графики поменяла у себя.
    #[serde(default, skip_serializing_if = "OutsideChoicesFile::is_empty")]
    pub outside: OutsideChoicesFile,
    /// Длина собственного содержимого растянутой копии графики.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_ticks: Option<i64>,
    /// Как убирать тряску камеры.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steadiness: Option<SteadinessFile>,
    /// Своё место в других форматах кадра.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<OwnPlaceFile>,
    // Метка связи с другими экземплярами того же материала.
    //
    // Поле добавлено после версии 1: старый файл его не знает, и это нормально —
    // отсутствующее поле означает «клип ни с чем не связан».
    #[serde(default)]
    pub link: Option<Number>,
}

// Содержимое клипа в файле: размеченное объединение по полю `kind`.
#[derive(Debug, Clone, Serialize, Deserialize)]
// Различаем варианты по полю `kind`, а не по наличию полей.
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ClipContentFile {
    // Экземпляр медиаисточника документа.
    Media {
        // Идентификатор источника, на который ссылается клип.
        source: Number,
    },
    // Собственный текст проекта.
    Text {
        // Текст клипа.
        text: String,
    },
    /// Частицы: снег, искры, конфетти.
    Particles {
        #[serde(flatten)]
        particles: Box<ParticlesFile>,
    },
    /// Сила: ветер, тяжесть, вихрь. Ручки лежат в физике клипа.
    Force,
    /// Вода, песок, снег. Ручки там же.
    Matter,
    /// Фигура, нарисованная самим редактором.
    Shape {
        /// Её вид: `rectangle`, `ellipse`…
        shape: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        values: KnobValuesFile,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        animation: Vec<AnimatedParameterFile<KnobValueFile>>,
        /// Контуры рисунка из файла: куски, а в них контуры.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        drawing: Vec<PieceFile>,
        /// Какой деталь пришла из файла.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<OriginFile>,
        /// За какими предметами едут концы линии.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_follow: Option<Box<FollowFile>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_follow: Option<Box<FollowFile>>,
        /// Титры, которые фигура облегает, каждый — номерами своих кусков.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fits: Vec<Vec<Number>>,
    },
    /// Слой эффектов; что он меняет, говорит поле `stream` клипа.
    Adjustment,
    /// Группа: своей картинки нет.
    Group {
        #[serde(default, skip_serializing_if = "is_default")]
        folded: bool,
    },
    /// Составной клип: номер одной из записей `compounds` проекта.
    Compound { compound: Number },
    /// Инструмент, который играет ноты или отвечает на удары.
    Instrument {
        #[serde(flatten)]
        performance: Box<PerformanceFile>,
    },
}

/// Текстовая presentation часть клипа. Она отделена от geometry и transform `StyleFile`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextPresentationFile {
    pub kind: TextKindFile,
    pub style: TextStyleFile,
    /// Шрифт и оформление; нет — титр простой.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<TextDesignFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<TextPartFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile>,
    /// Когда звучат слова; пусто — титр никто не произносит.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTimeFile>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TextKindFile {
    Title,
    Subtitle { origin: SubtitleOriginFile },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleOriginFile {
    Manual,
    // Прежнее имя осталось в файлах старых версий.
    #[serde(alias = "auto_caption_mock")]
    Automatic,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TextStyleFile {
    pub font_size_points: u16,
    pub color: TextColorFile,
    pub alignment: TextAlignmentFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextColorFile {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlignmentFile {
    Left,
    Center,
    Right,
}

/// Один назначенный клипу эффект.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectFile {
    pub id: Number,
    pub kind: EffectKindFile,
    pub enabled: bool,
    /// Имя, которое дал пользователь.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Папка из [`ClipFile::effect_folders`], в которой лежит правка.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Number>,
    /// Отметка правки, общей для нескольких клипов.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<SharedEffectFile>,
    /// Анимация ручек эффекта.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<MaskFile>,
    /// Сколько эффект уже идёт к началу клипа.
    #[serde(default, skip_serializing_if = "is_default")]
    pub head_start_ticks: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SharedEffectFile {
    pub id: Number,
    pub scope: ShareScopeFile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareScopeFile {
    Clips,
    Source,
}

/// Папка правок: подряд стоящие правки с её номером.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectFolderFile {
    pub id: Number,
    pub name: String,
    pub enabled: bool,
    pub order: FolderOrderFile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderOrderFile {
    InOrder,
    SideBySide,
}

/// Файлы одного эффекта, как они лежали в папке.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectCopyFile {
    /// Отпечаток содержимого.
    pub id: String,
    pub description: String,
    pub shaders: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectKindFile {
    /// Эффект каталога: значения ручек по их ключам.
    BuiltIn {
        /// До каталога переходов их имя лежало в поле `transition`.
        #[serde(alias = "transition")]
        effect: String,
        #[serde(default)]
        values: KnobValuesFile,
        /// Копия из [`ProjectFile::effects`]. Нет её — эффект считает сама программа.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copy: Option<String>,
    },
    /// Таблица цвета: сама она лежит в [`ProjectFile::luts`].
    Lut {
        table: String,
        /// `screen` или ключ профиля Log.
        input: String,
        /// Ручки стоят прямо здесь, рядом с входом.
        #[serde(flatten)]
        values: KnobValuesFile,
    },
    // Три вида из версий без видеодвижка: читаются как настоящие эффекты, больше не пишутся.
    TestTint {
        strength_percent: u8,
    },
    TestMonochrome,
    TestVignette {
        strength_percent: u8,
    },
    /// Чужой эффект: читать его некому, но настройки доедут до того, кто умеет.
    Unknown {
        provider_id: String,
        kind_id: String,
        #[serde(default, skip_serializing_if = "KnobValuesFile::is_empty")]
        values: KnobValuesFile,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copy: Option<String>,
    },
}

/// Переход хранит IDs обоих клипов boundary, а не хрупкую позицию в списке дорожки.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransitionFile {
    pub id: Number,
    /// Без одного из клипов это край: так до версии 24 писались появление и уход.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outgoing: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incoming: Option<Number>,
    pub duration_ticks: i64,
    pub kind: EffectKindFile,
}

// Полуоткрытый интервал времени в файле: начало и конец в тиках.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RangeFile {
    // Начало интервала в тиках.
    pub start_ticks: i64,
    // Конец интервала в тиках: сам конец в интервал не входит.
    pub end_ticks: i64,
}

// Точная дробь в файле.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RationalFile {
    // Числитель дроби.
    pub numerator: u64,
    // Знаменатель дроби.
    pub denominator: u64,
}

// Свойства клипа в файле: то, что показывает и правит инспектор.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StyleFile {
    // Масштаб объекта в процентах.
    pub scale: f32,
    // Независимый масштаб по Y: старый файл без поля получает scale по X.
    #[serde(default)]
    pub scale_y: Option<f32>,
    // Смещение по горизонтали в процентах кадра.
    pub pos_x: f32,
    // Смещение по вертикали в процентах кадра.
    pub pos_y: f32,
    /// Точка, вокруг которой клип растёт и вертится; у середины записи нет.
    #[serde(default, skip_serializing_if = "is_default")]
    pub pivot: [f32; 2],
    /// Место анимируется двумя отдельными ручками.
    #[serde(default, skip_serializing_if = "is_default")]
    pub separate_axes: bool,
    // Поворот в градусах.
    pub rotation: f32,
    // Непрозрачность в процентах.
    pub opacity: f32,
    // Сохранение пропорций при масштабировании.
    pub uniform_scale: bool,
    // Доля исходного объекта, вырезанная слева.
    #[serde(default)]
    pub crop_left: f32,
    // Доля исходного объекта, вырезанная справа.
    #[serde(default)]
    pub crop_right: f32,
    // Доля исходного объекта, вырезанная сверху.
    #[serde(default)]
    pub crop_top: f32,
    // Доля исходного объекта, вырезанная снизу.
    #[serde(default)]
    pub crop_bottom: f32,
    // Громкость клипа в процентах.
    pub volume: f32,
    // Режим наложения дорожки.
    pub blend: bool,
    /// Режим наложения; у обычного записи нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<String>,
    // Стабилизация изображения.
    pub stabilize: bool,
    /// Сколько шума убрать, в процентах.
    #[serde(rename = "noise_removal", default, skip_serializing_if = "is_zero")]
    pub denoise: u8,
    /// Какие детали прибавить.
    #[serde(default, skip_serializing_if = "is_default")]
    pub detail: DetailCareFile,
    // Автоматическое кадрирование.
    pub auto_reframe: bool,
}

// Маркер линейки в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkerFile {
    // Устойчивый идентификатор маркера.
    pub id: Number,
    // Время маркера на общей линейке в тиках.
    pub at_ticks: i64,
    // Подпись маркера: поле добавлено после версии 1, отсутствие означает «без подписи».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

// Описание документа в файле.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    /// Первый номер, которого в проекте ещё не выдавали: по самим объектам не узнать номеров, которые уже убрали.
    /// `None` — файл старше версии 51.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_number: Option<Number>,
    // Настройки проекта.
    pub settings: SettingsFile,
    /// Другие форматы кадра.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<FormatFile>,
    /// Зона площадки в основном кадре.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_zone: Option<SafeZoneFile>,
    // Источники документа.
    pub sources: Vec<SourceFile>,
    // Дорожки документа вместе с клипами.
    pub tracks: Vec<TrackFile>,
    // Маркеры линейки.
    pub markers: Vec<MarkerFile>,
    // Переходы появились после базового формата: отсутствие ключа означает пустой список.
    #[serde(default)]
    pub transitions: Vec<TransitionFile>,
    /// Составные клипы; у проекта без них записи нет.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compounds: Vec<CompoundFile>,
    /// Что исправили в распознанной речи.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speech_fixes: Vec<SpeechFixFile>,
    /// Предметы, отслеженные в файлах проекта.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<TrackedObjectFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<TableEntryFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instruments: Vec<InstrumentFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<PatternFile>,
    /// Темп, размер и лад. `None` — файл старше версии 52.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<MusicFile>,
    /// Таблицы цвета, которые нужны эффектам.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub luts: Vec<LutFile>,
    /// Копии использованных эффектов.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectCopyFile>,
}

/// Таблица цвета целиком. Есть хотя бы одна из двух ступеней.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LutFile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<LutStageFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube: Option<LutStageFile>,
}

/// Одна ступень таблицы.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LutStageFile {
    pub side: u32,
    pub low: [f32; 3],
    pub high: [f32; 3],
    /// Числа `f32` подряд в base64: текстом большая таблица заняла бы вдвое больше.
    pub colors: String,
}

/// Верный текст отрезка файла.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechFixFile {
    pub source: Number,
    pub start_ticks: i64,
    pub end_ticks: i64,
    pub text: String,
}

/// Составной клип: имя, длина и собственный монтаж.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompoundFile {
    pub id: Number,
    pub name: String,
    pub length_ticks: i64,
    pub streams: MediaStreamsFile,
    /// Файл, из которого графика пришла.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<DrawingFileFile>,
    /// Диаграмма, по которой собрано содержимое.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<super::charts::ChartFile>,
    /// Кадр содержимого, когда он не такой, как у проекта.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameSizeFile>,
    /// Шаблон, из которого графика пришла.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateMarkFile>,
    /// Ручки, вынесенные наружу, по порядку показа.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<OutsideKnobFile>,
    /// Появление и уход, поставленные рукой.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<EndLengthsFile>,
    /// Виды графики. Первый — само содержимое, у остальных записаны клипы, которые в них другие.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<LookFile>,
    pub tracks: Vec<TrackFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<MarkerFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<TransitionFile>,
}

/// Номер шаблона и его издание. Числа во всю ширину u64 пишутся строками: не всякая программа читает их точно.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateMarkFile {
    pub key: String,
    pub edition: String,
}

/// Один вид графики.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookFile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ClipFile>,
}

/// Другой формат кадра того же монтажа.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatFile {
    pub id: String,
    pub name: String,
    pub size: FrameSizeFile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<SafeZoneFile>,
}

/// Место у краёв, которое закроет площадка, долями кадра.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafeZoneFile {
    pub name: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Своё место клипа в одном формате. Действуют только части из `parts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnPlaceFile {
    pub format: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: FitFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PlacePartFile>,
    pub style: StyleFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathKeyFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_repeat: Option<RepeatFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_link: Option<LeadFile>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlacePartFile {
    Position,
    Size,
    Rotation,
    Crop,
    Shown,
    Room,
}

/// Как клип встаёт в кадр формата. Сторона — −1, 0 или 1 по ширине и по высоте.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FitFile {
    #[default]
    Auto,
    Fill,
    Whole,
    Hold {
        at: [i8; 2],
    },
}

/// Сколько места у строк титра.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RoomFile {
    pub longest: f32,
    pub overflow: super::text::OverflowFile,
    pub smallest: f32,
    pub most_lines: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<[i8; 2]>,
}

// Тесты схемы: имена полей и версия формата — это контракт файла.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля схемы.
    use super::*;
    // Импортируем разбор JSON: проверяем именно то, что попадёт в файл.
    use serde_json::Value;

    // Проверяем, что шапка и тело файла называют одни и те же поля.
    #[test]
    // Тест контракта имён.
    fn file_contract_uses_expected_keys() {
        // Собираем конверт с пустым документом.
        let envelope = FileEnvelope {
            // Имя формата.
            format: FORMAT_NAME.to_string(),
            // Версия формата.
            version: FORMAT_VERSION,
            identity: None,
            view: None,
            marks: WorkMarks::default(),
            copy: None,
            variants: None,
            physics_left_at: Vec::new(),
            // Пустой документ с эталонными настройками.
            project: ProjectFile {
                next_number: None,
                formats: Vec::new(),
                safe_zone: None,
                // Настройки записываются тремя разделами.
                settings: SettingsFile {
                    material_frame: None,
                    // Размер кадра.
                    frame_size: FrameSizeFile {
                        width: 1920,
                        height: 1080,
                    },
                    // Частота кадров.
                    frame_rate: FrameRateFile {
                        numerator: 30,
                        denominator: 1,
                    },
                    // Параметры звука.
                    audio: AudioFile {
                        sample_rate_hz: 48_000,
                        channels: 2,
                        master_db: 0.0,
                        ceiling_db: 0.0,
                    },
                    preview_quality: None,
                    keep_ends: KeepEndsFile::Graphics,
                    motion_blur: MotionBlurFile::default(),
                },
                // Источников нет.
                sources: Vec::new(),
                // Дорожек нет.
                tracks: Vec::new(),
                // Маркеров нет.
                markers: Vec::new(),
                // Переходов в пустом документе нет.
                transitions: Vec::new(),
                compounds: Vec::new(),
                speech_fixes: Vec::new(),
                objects: Vec::new(),
                tables: Vec::new(),
                instruments: Vec::new(),
                patterns: Vec::new(),
                music: None,
                luts: Vec::new(),
                effects: Vec::new(),
            },
        };
        // Печатаем конверт в текст файла.
        let text = serde_json::to_string(&envelope).expect("схема должна сериализоваться");
        // Разбираем текст обратно в свободное дерево значений.
        let value: Value = serde_json::from_str(&text).expect("текст обязан быть JSON");
        // Корень файла состоит ровно из шапки и проекта.
        let root = value.as_object().expect("корень файла — объект");
        // Проверяем имена полей корня.
        assert_eq!(
            root.keys().collect::<Vec<_>>(),
            vec!["format", "project", "version"]
        );
        // Тело проекта содержит все document-owned разделы, включая transitions.
        let project = value["project"].as_object().expect("проект — объект");
        // Проверяем разделы тела: состояния интерфейса и истории здесь нет.
        assert_eq!(
            project.keys().collect::<Vec<_>>(),
            vec!["markers", "settings", "sources", "tracks", "transitions"]
        );
        // Версия в файле — текущая.
        assert_eq!(value["version"].as_u64(), Some(u64::from(FORMAT_VERSION)));
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipMotionFile {
    #[default]
    Forward,
    Reverse,
    Hold,
}

/// Длины плавного нарастания и затухания звука в тиках.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FadesFile {
    #[serde(default)]
    pub in_ticks: i64,
    #[serde(default)]
    pub out_ticks: i64,
}

pub(super) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

// Подпись задаёт serde: значение приходит ссылкой.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(percent: &u8) -> bool {
    *percent == 0
}
