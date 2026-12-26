//! Общие средства тестов: временный каталог, подставная запись и сборка документа.
//! Модуль собирается только для `cargo test`: в сборке приложения его нет.
//! Он существует, чтобы тесты файла проекта и тесты приложения проверяли одно и то же
//! поведение одними и теми же средствами, а не заводили по своей копии.

// Импортируем работу с файлами и правами доступа.
use std::fs;
// Импортируем вид ошибки ввода-вывода: подставная запись умеет отказывать.
use std::io;
// Импортируем смену прав доступа: тесты проверяют запрет записи и чтения.
use std::os::unix::fs::PermissionsExt;
// Импортируем пути: тесты работают с настоящими файлами.
use std::path::{Path, PathBuf};
// Импортируем счётчик: имена временных каталогов не должны совпадать.
use std::sync::atomic::{AtomicU64, Ordering};
// Импортируем системное время: подставная запись сообщает своё время.
use std::time::SystemTime;

// Импортируем наборы данных: проверки идут на настоящих документах.
use crate::model::fixtures::{Fixture, FixtureId};
// Импортируем виды идентификаторов: описание документа собирается из устойчивых номеров.
use crate::model::ids::{ClipId, MediaId, TrackId};
// Импортируем вид содержимого источника.
use crate::model::media::{MediaKind, MediaStreams};
// Импортируем типы документа.
use crate::model::project::{ClipContent, Project, Speed, TrackKind};
// Импортируем сборку документа из описания.
use crate::model::project::restore::{
    ClipRestore, MontageRestore, ProjectRestore, SourceRestore, TrackRestore,
};
// Импортируем настройки проекта.
use crate::model::settings::ProjectSettings;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};
// Импортируем причину отказа записи и типаж исполнителя записи.
use crate::project_file::{ProjectWriter, WriteError};

// Временный каталог теста: он исчезает вместе с тестом.
pub(crate) struct TempDir {
    // Путь каталога.
    path: PathBuf,
}

// Реализация временного каталога.
impl TempDir {
    // Создаём каталог с уникальным именем.
    pub(crate) fn new(
        // Тема теста: по ней каталог узнаётся среди прочих.
        name: &str,
    ) -> Self {
        // Счётчик различает каталоги внутри одного процесса.
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        // Берём очередной номер.
        let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
        // Собираем путь в системном каталоге временных файлов.
        let path = std::env::temp_dir().join(format!(
            // Имя включает тему теста, номер процесса и счётчик.
            "fasticreator-test-{}-{}-{}",
            name,
            std::process::id(),
            nonce
        ));
        // Создаём каталог вместе с родителями.
        fs::create_dir_all(&path).expect("временный каталог должен создаваться");
        // Отдаём готовый каталог.
        Self { path }
    }

    // Отдаём путь каталога.
    pub(crate) fn path(&self) -> &Path {
        // Возвращаем корень временного каталога.
        &self.path
    }

    // Собираем путь файла внутри каталога.
    pub(crate) fn file(
        &self,
        // Имя файла внутри каталога.
        name: &str,
    ) -> PathBuf {
        // Склеиваем корень каталога с именем файла.
        self.path.join(name)
    }

    // Перечисляем имена того, что лежит в каталоге: проверка следов записи.
    pub(crate) fn entries(&self) -> Vec<String> {
        // Читаем каталог и сортируем имена для устойчивого сравнения.
        let mut names: Vec<String> = fs::read_dir(&self.path)
            .expect("каталог теста должен читаться")
            .map(|entry| {
                // Имя файла приводим к строке.
                entry
                    .expect("элемент каталога должен читаться")
                    .file_name()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        // Порядок файловой системы не определён: сортируем.
        names.sort();
        // Отдаём список имён.
        names
    }
}

// Уборка временного каталога после теста.
impl Drop for TempDir {
    // Убираем каталог вместе с содержимым.
    fn drop(&mut self) {
        // Тест мог снять права: возвращаем их, иначе уборка не удастся.
        let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o700));
        // Удаляем каталог со всем содержимым.
        let _ = fs::remove_dir_all(&self.path);
    }
}

// Подставной исполнитель записи: он сообщает заданное время и умеет отказать.
pub(crate) struct FakeWriter {
    // Время, которое исполнитель объявляет временем успешной записи.
    written_at: SystemTime,
    // Отказ, если запись должна не удаться.
    failure: Option<io::ErrorKind>,
}

// Реализация подставного исполнителя.
impl FakeWriter {
    // Исполнитель, который всегда записывает успешно и сообщает заданное время.
    pub(crate) fn reporting(
        // Время успешной записи.
        written_at: SystemTime,
    ) -> Self {
        // Сохраняем время успешной записи.
        Self {
            // Время успешной записи.
            written_at,
            // Отказа нет.
            failure: None,
        }
    }

    // Исполнитель, который отказывает с заданным видом ошибки.
    pub(crate) fn failing(
        // Вид отказа ввода-вывода.
        kind: io::ErrorKind,
    ) -> Self {
        // Сохраняем причину отказа.
        Self {
            // Время не понадобится: запись не удастся.
            written_at: SystemTime::UNIX_EPOCH,
            // Заданный отказ.
            failure: Some(kind),
        }
    }
}

// Реализация типажа записи для подставного исполнителя.
impl ProjectWriter for FakeWriter {
    // Выполняем запись или отказываем.
    fn write(&self, path: &Path, _bytes: &[u8]) -> Result<SystemTime, WriteError> {
        // Отказ возвращается без обращения к диску.
        if let Some(kind) = self.failure {
            return Err(WriteError::Write {
                // Путь, по которому пытались писать.
                path: path.to_path_buf(),
                // Вид отказа.
                kind,
            });
        }
        // Успешная запись сообщает своё время.
        Ok(self.written_at)
    }
}

// Подставной исполнитель записи: первая попытка отказывает, дальше запись идёт на диск.
pub(crate) struct FlakyWriter {
    // Осталась ли впереди неудачная попытка.
    fail_next: std::sync::atomic::AtomicBool,
    // Настоящая запись, которой заканчиваются успешные попытки.
    atomic: crate::project_file::AtomicProjectWriter,
}

// Реализация подставного исполнителя с одной неудачей.
impl FlakyWriter {
    // Создаём исполнителя, который откажет на первой записи.
    pub(crate) fn failing_once() -> Self {
        // Первая попытка неудачна, дальше запись проходит по-настоящему.
        Self {
            // Отказ ждёт первой записи.
            fail_next: std::sync::atomic::AtomicBool::new(true),
            // Успешные попытки пишут настоящий файл.
            atomic: crate::project_file::AtomicProjectWriter::new(),
        }
    }
}

// Реализация типажа записи: первый вызов отказывает, дальше запись проходит.
impl ProjectWriter for FlakyWriter {
    // Выполняем запись или отказываем.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<SystemTime, WriteError> {
        // Отказ отдаётся ровно один раз.
        if self.fail_next.swap(false, Ordering::Relaxed) {
            return Err(WriteError::Write {
                // Путь, по которому пытались писать.
                path: path.to_path_buf(),
                // Вид отказа: каталог недоступен.
                kind: io::ErrorKind::PermissionDenied,
            });
        }
        // Следующая попытка действительно записывает файл.
        self.atomic.write(path, bytes)
    }
}

// Загружаем документ набора данных.
pub(crate) fn fixture_project(
    // Набор данных.
    id: FixtureId,
) -> Project {
    // Набор отдаёт документ и каталог библиотеки: документу нужен только первый.
    Fixture::load(id).into_project()
}

// Собираем документ с одним источником, у которого записан путь к файлу.
pub(crate) fn project_with_asset_path(
    // Путь файла материала.
    asset_path: &str,
) -> Project {
    // Собираем описание: один видеоисточник, одна дорожка, один клип.
    let parts = ProjectRestore {
        formats: Default::default(),
        tables: Vec::new(),
        // Настройки проекта по умолчанию.
        settings: ProjectSettings::default(),
        // Источник с путём к файлу материала.
        sources: vec![SourceRestore {
            // Идентификатор источника.
            id: MediaId::from_value(1),
            // Имя источника.
            name: "clip.mp4".to_string(),
            // Видеоматериал.
            kind: MediaKind::Video,
            // Видеофайл несёт один поток.
            streams: Some(MediaStreams::only(MediaKind::Video)),
            // Длительность материала.
            duration: Time::try_from_secs_f64(20.0).unwrap(),
            // Вспомогательный source создан без отчёта разбора, поэтому geometry неизвестна.
            frame_size: None,
            frame_rate: None,
            color: Default::default(),
            still: false,
            // Путь к файлу материала.
            corrections: Default::default(),
            asset_path: Some(asset_path.to_string()),
        }],
        // Одна видеодорожка с одним клипом.
        montage: MontageRestore {
            tracks: vec![TrackRestore {
                // Идентификатор дорожки.
                id: TrackId::from_value(2),
                // Видеодорожка принимает видеоматериал.
                kind: TrackKind::Video,
                // Подпись дорожки.
                name: "V1".to_string(),
                // Дорожка видима.
                visible: true,
                // Правки разрешены.
                locked: false,
                // Звук включён.
                muted: false,
                effects: Default::default(),
                mix: Default::default(),
                // Один клип на дорожке.
                clips: vec![ClipRestore {
                    frames: Default::default(),
                    // Идентификатор клипа.
                    id: ClipId::from_value(3),
                    // Подпись клипа.
                    name: "clip".to_string(),
                    // Ссылка на источник материала.
                    content: ClipContent::Media(MediaId::from_value(1)),
                    // Медиаклип не имеет text presentation.
                    text_presentation: None,
                    // Клип берёт видеопоток источника.
                    stream: Some(MediaKind::Video),
                    // Диапазон на таймлайне.
                    timeline: TimeRange::new(Time::ZERO, Time::try_from_secs_f64(5.0).unwrap())
                        .unwrap(),
                    // Материал начинается с начала источника.
                    source_start: Time::ZERO,
                    // Обычная скорость.
                    speed: Speed::NORMAL.into(),
                    speed_rendering: Default::default(),
                    motion: Default::default(),
                    motions: Default::default(),
                    blur: Default::default(),
                    ends: Default::default(),
                    enabled: true,
                    fades: Default::default(),
                    voice_care: Default::default(),
                    steadiness: None,
                    // Свойства клипа по умолчанию.
                    style: Default::default(),
                    // Fixture начинается без keyframe-анимации.
                    keyframes: Default::default(),
                    // Fixture начинается без effects.
                    effects: Default::default(),
                    masks: crate::model::mask::MaskStack::default(),
                    silhouette: crate::model::mask::MaskStack::default(),
                    follow: None,
                    repaint: Default::default(),
                    outside: Default::default(),
                    content_length: None,
                    belonging: None,
                    beside: None,
                    matte: None,
                    pins: Default::default(),
                    copies: None,
                    physics: None,
                    // Клип ни с чем не связан.
                    link: None,
                }],
            }],
            // Маркеров нет.
            markers: Vec::new(),
            // Переходов нет.
            transitions: Vec::new(),
        },
        compounds: Vec::new(),
        speech_fixes: Vec::new(),
        objects: Vec::new(),
    };
    // Собираем документ: описание заведомо корректно.
    Project::restore(parts).expect("описание должно собраться")
}

/// Таблица цвета, которая ничего не меняет: важно только её имя.
pub(crate) fn lut_named(name: &str) -> std::sync::Arc<color::Lut> {
    let corners =
        (0..8).map(|index| [index & 1, index >> 1 & 1, index >> 2].map(|step| step as f32));
    let cube = color::RawStage {
        side: 2,
        domain: color::Domain::UNIT,
        colors: corners.collect(),
    };
    std::sync::Arc::new(color::Lut::new(name.into(), None, Some(cube)).unwrap())
}

/// Склейка двух клипов.
pub(crate) const fn cut(
    outgoing: crate::model::ids::ClipId,
    incoming: crate::model::ids::ClipId,
) -> crate::model::creative::Joint {
    crate::model::creative::Joint::Cut { outgoing, incoming }
}

/// Постоянное имя ручки или варианта.
pub(crate) fn knob(name: &str) -> property::Id {
    property::Id::new(name).expect("имя ручки")
}

/// Эффект каталога, у которого одна ручка стоит на `value`.
pub(crate) fn tuned(
    effect: crate::model::effects::BuiltInEffect,
    name: &str,
    value: f32,
) -> crate::model::creative::EffectKind {
    let factory = crate::model::creative::EffectKind::from(effect);
    let changed = factory.with_value(knob(name), &value.into());
    changed.expect("такая ручка у эффекта есть")
}

/// Файлы своего перехода: приходящая картинка опускается сверху, край её размыт ручкой.
pub(crate) fn sample_transition_files() -> effect_catalog::EffectFiles {
    let description = r#"
format_version = 1
id = "curtain"
name = "Curtain"
about = "The next clip comes down like a curtain"
category = "Transitions"
applies_to = "cut"

[[knob]]
id = "softness"
name = "Softness"
about = "How blurred the edge is"
type = "float"
default = 10
unit = "percent"
slider = [0, 100]

[[pass]]
shader = "curtain.wgsl"
with = ["incoming"]
"#;
    let shader = "struct Params { softness: f32 }

fn pixel(outgoing: Light, incoming: Light, at: Place, p: Params) -> Light {
    let edge = at.progress * (1.0 + p.softness / 100.0);
    let share = smoothstep(0.0, max(p.softness / 100.0, 0.001), edge - at.uv.y);
    return mix(outgoing, incoming, share);
}
";
    effect_catalog::EffectFiles::new(description, [("curtain.wgsl", shader)])
}

/// Образец описания: многопроходный эффект с ручками всех видов, которого нет среди встроенных.
pub(crate) fn sample_files() -> effect_catalog::EffectFiles {
    macro_rules! file {
        ($name:literal) => {
            include_str!(concat!(
                "../crates/effect-catalog/samples/anamorphic-flare/",
                $name
            ))
        };
    }
    let shaders = [
        ("bright.wgsl", file!("bright.wgsl")),
        ("streak.wgsl", file!("streak.wgsl")),
        ("star.wgsl", file!("star.wgsl")),
        ("compose.wgsl", file!("compose.wgsl")),
    ];
    effect_catalog::EffectFiles::new(file!("effect.toml"), shaders)
}

/// Эффект из папки образцов `samples`: читается с диска так же, как папка пользователя.
pub(crate) fn folder_files(name: &str) -> effect_catalog::EffectFiles {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/effect-catalog/samples");
    let folder = samples.join(name);
    let shaders: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "wgsl"))
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(&path).unwrap())
        })
        .collect();
    let description = fs::read_to_string(folder.join("effect.toml")).unwrap();
    let shaders = shaders
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()));
    effect_catalog::EffectFiles::new(&description, shaders)
}

pub(crate) fn folder_effect(name: &str) -> crate::model::creative::EffectKind {
    let effect = effect_catalog::Effect::from_files(folder_files(name)).unwrap();
    let settings = effect_catalog::Settings::new(std::sync::Arc::new(effect));
    crate::model::creative::EffectKind::Catalog(settings)
}

/// Кладёт файлы эффекта в папку `folder`, как это сделал бы автор.
pub(crate) fn write_effect(folder: &Path, files: &effect_catalog::EffectFiles) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("effect.toml"), &files.description).unwrap();
    for (name, text) in &files.shaders {
        fs::write(folder.join(name), text.as_ref()).unwrap();
    }
}

/// Встроенный переход с заводскими ручками.
pub(crate) fn transition(name: &str) -> crate::model::creative::EffectKind {
    let transitions = effect_catalog::built_in::transitions();
    let effect = transitions
        .iter()
        .find(|effect| effect.id().as_str() == name);
    effect
        .unwrap_or_else(|| panic!("нет перехода {name}"))
        .into()
}

pub(crate) fn sample_effect() -> crate::model::creative::EffectKind {
    let files = sample_files();
    let effect = effect_catalog::Effect::from_files(files).expect("образец описан верно");
    let settings = effect_catalog::Settings::new(std::sync::Arc::new(effect));
    crate::model::creative::EffectKind::Catalog(settings)
}

/// Число ручки эффекта, который дошёл до движка.
pub(crate) fn engine_knob(effect: &media_engine::timeline::VideoEffect, name: &str) -> f32 {
    let media_engine::timeline::VideoEffect::Catalog { settings, .. } = effect else {
        panic!("ожидался эффект каталога: {effect:?}");
    };
    let value = settings.value(knob(name)).and_then(|value| value.number());
    value.unwrap_or_else(|| panic!("нет числа {name}: {effect:?}"))
}
