//! Сборка документа из внешнего описания.
//! Это единственный вход, через который документ появляется не из команд монтажа, а извне:
//! файл проекта приносит готовые идентификаторы, диапазоны и порядок объектов.
//! Поэтому здесь собраны все проверки, которые обычно делают команды владельца:
//! повторяющиеся идентификаторы, ссылки на отсутствующие источники, диапазоны и вид дорожки.
//! Частично разобранное описание документом не становится: при первой ошибке возвращается отказ.

// Импортируем стандартные коллекции: множество занятых номеров и дорожки групп связей.
use super::frames::Formats;
use super::{ClipEnds, EndLengths, TemplateMark};
use crate::file_stamp::ContentMark;
use crate::model::belonging::Belonging;
use crate::model::beside::Beside;
use crate::model::copies::{Copies, ZoneNumber};
use crate::model::drawing::DrawingFile;
use crate::model::frame_place::FramePlaces;
use crate::model::mask::MaskStack;
use crate::model::matte::Matte;
use crate::model::motion::ClipMotions;
use crate::model::motion_blur::ClipBlur;
use crate::model::outside::{OutsideChoices, OutsideKnob};
use crate::model::physics::Physics;
use crate::model::pins::{PinNumber, Pins};
use crate::model::repaint::Repaint;
use crate::model::simulation::ForceNumber;
use crate::model::sound_care::VoiceCare;
use crate::model::sound_mix::TrackMix;
use crate::model::source_color::SourceColor;
use crate::model::speech_fixes::SpeechFix;
use crate::model::steadiness::Steadiness;
use property::Id;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

// Импортируем стиль клипа: описание приносит его целиком.
use crate::model::band::Band;
use crate::model::clip_style::ClipStyle;
use crate::model::creative::{EffectInstance, EffectKind, EffectStack, Joint, Transition};
use crate::model::instrument::Instrument;
use crate::model::keyframe::ClipKeyframes;
use crate::model::music::Music;
use crate::model::pattern::Pattern;
use crate::model::text::TextPresentation;
// Импортируем причину отказа модели: сюда приходят отказы источников.
use crate::model::error::ModelError;
// Импортируем виды идентификаторов: причина отказа обязана называть вид объекта.
use crate::model::ids::{
    ClipId, CompoundId, IdAllocator, IdKind, InstrumentId, LinkGroupId, MarkerId, MediaId,
    ObjectId, PatternId, TableId, TrackId, TransitionId,
};
// Импортируем маркер линейки: он принадлежит документу, а не дорожке.
use crate::model::marker::{Marker, MarkerOpError, normalize_marker_name};
// Импортируем источник и его реестр: уникальность источников держит реестр.
use crate::model::media::{MediaKind, MediaLibrary, MediaSource, MediaStreams};
// Импортируем настройки и размер видеокадра: source geometry уже проверена при чтении файла.
use crate::model::settings::{FrameRate, FrameSize, ProjectSettings};
use crate::model::speed_curve::{SpeedCurve, SpeedRendering};
// Импортируем точное время и полуоткрытые интервалы документа.
use crate::model::table::TableSpec;
use crate::model::time::{Time, TimeRange};
use crate::model::tracking::{Follow, ObjectSpec};

// Импортируем типы документа, которые собираются из описания.
use super::{
    Clip, ClipContent, ClipFades, ClipMotion, ClipOpError, Compound, FrameFormat, Look, Project,
    SequenceId, Track, TrackKind, parts,
};
// Импортируем правило совместимости дорожки и материала: им пользуется и команда вставки клипа.

// Описание медиаисточника в прочитанном файле.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRestore {
    // Идентификатор, записанный в файле: он обязан остаться прежним.
    pub id: MediaId,
    // Имя источника для библиотеки.
    pub name: String,
    // Вид содержимого: видео или звук. Для источника с двумя потоками это основной вид.
    pub kind: MediaKind,
    // Потоки материала, если они записаны: у старого файла их выводит вид.
    pub streams: Option<MediaStreams>,
    // Полная длительность материала.
    pub duration: Time,
    // Собственная геометрия видеопотока, если она была в файле проекта.
    pub frame_size: Option<FrameSize>,
    /// Частота кадров видео, если её записали.
    pub frame_rate: Option<FrameRate>,
    /// Неподвижная картинка.
    pub still: bool,
    pub color: SourceColor,
    /// Общие правки файла для его клипов.
    pub corrections: EffectStack,
    // Путь к файлу материала, если он записан в файле проекта.
    pub asset_path: Option<String>,
    /// Каким содержимое файла видели в последний раз и каким — впервые.
    pub content: [Option<ContentMark>; 2],
}

// Описание клипа в прочитанном файле.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipRestore {
    // Устойчивый идентификатор клипа.
    pub id: ClipId,
    // Подпись клипа.
    pub name: String,
    // Содержимое: ссылка на источник или собственный текст проекта.
    pub content: ClipContent,
    // Text presentation из файла; legacy text без поля получает default при сборке Project.
    pub text_presentation: Option<TextPresentation>,
    // Поток источника, который берёт клип.
    //
    // Записан только в файле нового вида: у файла прежнего вида его выводит вид источника.
    pub stream: Option<MediaKind>,
    // Диапазон клипа на таймлайне.
    pub timeline: TimeRange,
    // Точка входа в материал источника.
    pub source_start: Time,
    pub speed: SpeedCurve,
    pub speed_rendering: SpeedRendering,
    /// Направление хода по материалу.
    pub motion: ClipMotion,
    /// Виден и слышен ли клип в готовом монтаже.
    pub enabled: bool,
    /// Плавное появление и исчезновение.
    pub fades: ClipFades,
    pub motions: ClipMotions,
    pub ends: ClipEnds,
    pub blur: ClipBlur,
    pub voice_care: VoiceCare,
    pub steadiness: Option<Steadiness>,
    pub frames: FramePlaces,
    // Внешний вид клипа: свойства инспектора.
    pub style: ClipStyle,
    // Проверенные keyframe-дорожки клипа.
    pub keyframes: ClipKeyframes,
    // Effects/filters уже разобраны файловым слоем и сохраняют порядок instances.
    pub effects: EffectStack,
    pub masks: MaskStack,
    pub silhouette: MaskStack,
    /// Предмет, за которым клип едет.
    pub follow: Option<Follow>,
    /// Кому клип принадлежит.
    pub belonging: Option<Belonging>,
    pub beside: Option<Beside>,
    pub matte: Option<Matte>,
    pub pins: Pins,
    pub copies: Option<Copies>,
    pub physics: Option<Physics>,
    pub repaint: Repaint,
    pub outside: OutsideChoices,
    pub content_length: Option<Time>,
    // Метка связи с другими экземплярами того же материала.
    pub link: Option<LinkGroupId>,
}

// Описание дорожки в прочитанном файле.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRestore {
    // Устойчивый идентификатор дорожки.
    pub id: TrackId,
    // Вид дорожки: видео, текст или звук.
    pub kind: TrackKind,
    // Подпись дорожки в заголовке.
    pub name: String,
    // Видимость дорожки на холсте.
    pub visible: bool,
    // Запрет правок клипов дорожки.
    pub locked: bool,
    // Приглушение звука дорожки.
    pub muted: bool,
    pub mix: TrackMix,
    pub effects: EffectStack,
    // Клипы дорожки: порядок в файле не важен, дорожка сама держит порядок по времени.
    pub clips: Vec<ClipRestore>,
}

// Описание маркера линейки в прочитанном файле.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerRestore {
    // Устойчивый идентификатор маркера.
    pub id: MarkerId,
    // Время маркера на общей линейке.
    pub at: Time,
    // Подпись маркера, если она записана в файле.
    pub name: Option<String>,
}

// Полное описание документа, прочитанного из файла.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRestore {
    // Настройки проекта: размер кадра, частота кадров и звук.
    pub settings: ProjectSettings,
    pub formats: Formats,
    // Источники документа.
    pub sources: Vec<SourceRestore>,
    pub montage: MontageRestore,
    pub compounds: Vec<CompoundRestore>,
    /// Исправления речи по файлам.
    pub speech_fixes: Vec<(MediaId, SpeechFix)>,
    /// Отслеженные предметы.
    pub objects: Vec<(ObjectId, ObjectSpec)>,
    pub tables: Vec<(TableId, TableSpec)>,
    pub instruments: Vec<(InstrumentId, Instrument)>,
    pub patterns: Vec<(PatternId, Pattern)>,
    pub music: Music,
    /// Первый невыданный номер, если файл его помнит.
    pub next_number: Option<u64>,
}

/// Документ, собранный из описания.
#[derive(Debug)]
pub struct Restored {
    pub document: Project,
    /// Клипы, которые в файле держались друг за друга по кругу: такую связь не удержать, и её сняли.
    pub untied: Vec<ClipId>,
}

/// Один монтаж из файла: главный или содержимое составного клипа.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MontageRestore {
    // Дорожки вместе с клипами.
    pub tracks: Vec<TrackRestore>,
    // Маркеры линейки.
    pub markers: Vec<MarkerRestore>,
    // Переходы с конкретными IDs boundary-клипов.
    pub transitions: Vec<TransitionRestore>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompoundRestore {
    pub id: CompoundId,
    pub name: String,
    pub length: Time,
    pub streams: MediaStreams,
    pub file: Option<DrawingFile>,
    pub chart: Option<crate::model::chart::Chart>,
    /// Свой кадр содержимого.
    pub frame: Option<FrameSize>,
    pub template: Option<TemplateMark>,
    pub outside: Vec<OutsideKnob>,
    pub ends: Option<EndLengths>,
    pub looks: Vec<LookRestore>,
    pub montage: MontageRestore,
}

/// Вид графики в прочитанном файле: клипы, которые в нём другие.
#[derive(Debug, Clone, PartialEq)]
pub struct LookRestore {
    pub id: Id,
    pub name: String,
    pub clips: Vec<ClipRestore>,
}

/// Описание transition из файла до проверки существования boundary внутри Project.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionRestore {
    pub id: TransitionId,
    pub joint: Joint,
    pub duration: Time,
    pub kind: EffectKind,
}

/// Скопированный кусок монтажа: у каждого клипа названа его дорожка и была ли она главной.
#[derive(Debug, Clone, PartialEq)]
pub struct FragmentRestore {
    pub anchor: Time,
    pub clips: Vec<(TrackId, bool, ClipRestore)>,
    pub transitions: Vec<TransitionRestore>,
    /// Инструменты и ноты этих клипов.
    pub band: Band,
}

// Причины отказа при сборке документа из описания.
// Отказы модели, монтажа и маркеров переносятся сюда целиком: у документа один словарь причин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreError {
    // Номер объекта равен нулю: такие номера документ не выдаёт.
    ZeroId {
        // Вид объекта, у которого найден нулевой номер.
        kind: IdKind,
    },
    // Один и тот же номер занят двумя объектами документа.
    DuplicateId {
        // Вид объекта, который пытался занять занятый номер.
        kind: IdKind,
        // Сам повторно использованный номер.
        value: u64,
    },
    /// Составной клип без длины: показать его нечем.
    EmptyCompound,
    // Источник не прошёл проверки модели: имя, длительность или путь.
    SourceRejected(ModelError),
    // Клип не прошёл проверки документа: ссылка, диапазон или вид дорожки.
    ClipRejected(ClipOpError),
    // Маркер не прошёл проверки линейки: отрицательное время или занятый кадр.
    MarkerRejected(MarkerOpError),
    // Свободных номеров идентификаторов больше нет.
    IdSpaceExhausted,
}

// Реализация сборки документа.
impl Project {
    // Собираем документ из описания, проверяя его целиком.
    // Проверки идут в том же порядке, что и монтаж: сначала источники, потом дорожки с клипами,
    // потом маркеры. Любая ошибка отменяет сборку: недособранный документ наружу не выходит.
    pub fn restore(parts: ProjectRestore) -> Result<Self, RestoreError> {
        Self::restore_telling(parts).map(|restored| restored.document)
    }

    /// То же вместе с тем, чем пришлось поступиться.
    pub fn restore_telling(parts: ProjectRestore) -> Result<Restored, RestoreError> {
        let mut claims = Claims::default();
        // Собираем реестр источников: клипы будут ссылаться на него.
        let mut media = MediaLibrary::default();
        // Проверяем и складываем источники.
        for source in parts.sources {
            // Номер источника обязан быть свободным и ненулевым.
            claim_id(IdKind::MediaSource, source.id.value(), &mut claims.ids)?;
            // Собираем источник теми же конструкторами, что и команда добавления.
            let built = MediaSource::new(
                // Потоки источника или выводятся из вида у старого файла.
                source.id,
                &source.name,
                source.streams.unwrap_or(MediaStreams::only(source.kind)),
                source.duration,
            )
            // Отказ модели переносим в причину сборки.
            .map_err(RestoreError::SourceRejected)?;
            let built = if source.still {
                built.into_still_image()
            } else {
                built
            };
            // Геометрия видеопотока проверяется тем же конструктором, что и новая команда.
            let built = match source.frame_size {
                // Размер возможен только вместе с видеопотоком.
                Some(frame_size) => built
                    .with_frame_size(frame_size)
                    .map_err(RestoreError::SourceRejected)?,
                // Старый файл не обязан знать геометрию source.
                None => built,
            };
            for effect in source.corrections.instances() {
                claims.claim_effect(effect)?;
            }
            let built = built
                .with_color(source.color)
                .with_corrections(source.corrections);
            let built = match source.frame_rate {
                Some(frame_rate) => built.with_frame_rate(frame_rate),
                None => built,
            };
            // Путь записываем только тогда, когда он был в файле.
            let built = match source.asset_path.as_deref() {
                // Пустой путь отклоняет сама модель источника.
                Some(path) => built
                    .with_asset_path(path)
                    .map_err(RestoreError::SourceRejected)?,
                // Источник без пути остаётся непривязанным к файлу.
                None => built,
            };
            let [now, first] = source.content;
            let built = built.with_content(now, first);
            // Кладём источник в реестр: повтор номера отсекает и сам реестр.
            media.add(built).map_err(RestoreError::SourceRejected)?;
        }
        let mut project = Self::new(parts.settings);
        project.media = media;
        claims.note_names(parts.formats.iter().map(FrameFormat::id));
        project.formats = parts.formats;
        for (source, fix) in parts.speech_fixes {
            project
                .remember_speech_fix(source, fix)
                .map_err(RestoreError::ClipRejected)?;
        }
        for (id, object) in parts.objects {
            claim_id(IdKind::TrackedObject, id.value(), &mut claims.ids)?;
            project
                .restore_tracked_object(id, object)
                .map_err(RestoreError::ClipRejected)?;
        }
        for (id, table) in parts.tables {
            claim_id(IdKind::Table, id.value(), &mut claims.ids)?;
            project.restore_table(id, table);
        }
        project.music = Arc::new(parts.music);
        for (id, instrument) in parts.instruments {
            claim_id(IdKind::Instrument, id.value(), &mut claims.ids)?;
            project.band.instruments.put(id, instrument);
        }
        for (id, pattern) in parts.patterns {
            claim_id(IdKind::Pattern, id.value(), &mut claims.ids)?;
            for (_, note, _) in pattern.notes() {
                claim_id(IdKind::Note, note.value(), &mut claims.ids)?;
            }
            project.band.patterns.put(id, pattern);
        }
        // Сначала заводим все составные клипы: они могут лежать друг в друге в любом порядке.
        let mut montages = vec![(SequenceId::Root, parts.montage)];
        let mut looks = Vec::new();
        for compound in parts.compounds {
            claim_id(IdKind::Compound, compound.id.value(), &mut claims.ids)?;
            if compound.length <= Time::ZERO {
                return Err(RestoreError::EmptyCompound);
            }
            claims.note_names(compound.looks.iter().map(|look| look.id));
            claims.note_names(compound.outside.iter().map(|knob| knob.id));
            montages.push((SequenceId::Compound(compound.id), compound.montage));
            looks.push((compound.id, compound.looks));
            let restored = Compound::restored(
                compound.id,
                compound.name,
                compound.length,
                compound.streams,
            );
            let restored = restored
                .with_file(compound.file)
                .with_chart(compound.chart)
                .with_ends(compound.ends)
                .with_frame(compound.frame)
                .with_template(compound.template);
            project.restore_compound(restored.with_outside(compound.outside));
        }
        for (sequence, montage) in montages {
            project
                .in_sequence(sequence, |project| {
                    project.restore_montage(montage, &mut claims)
                })
                .map_err(|_| RestoreError::EmptyCompound)??;
        }
        let outside_looks = claims.ids.clone();
        for (compound, looks) in looks {
            project.restore_looks(compound, looks, &mut claims)?;
        }
        // По найденному инструменту клип отвечает о своих ручках: без этого открытый проект молчал бы до первой правки.
        project.tie_instruments();
        // Привязка к предмету, которого в файле нет, не повод отнимать у человека проект.
        let untied = project.untie_what_cannot_hold();
        project.break_sound_circles();
        // Продолжаем нумерацию после самого большого номера документа и после всего, что в нём выдавали раньше:
        // иначе новые объекты получили бы уже занятые номера.
        let met = claims.ids.iter().chain(&claims.inner).copied();
        project.ids = IdAllocator::resumed(met.max(), parts.next_number)
            // Исчерпание номеров — тоже отказ, а не молчаливое повторение значений.
            .ok_or(RestoreError::IdSpaceExhausted)?;
        project.renumber_clashing_looks(&outside_looks);
        // Файл, исправленный руками, мог разойтись с длиной содержимого.
        project.follow_compounds();
        project.adopt_numbers();
        // Отдаём собранный документ.
        Ok(Restored {
            document: project,
            untied,
        })
    }

    /// Собирает клип из описания. `link` — связь, которую ему оставили.
    pub(super) fn build_clip(
        &self,
        clip: ClipRestore,
        link: Option<LinkGroupId>,
    ) -> Result<Clip, RestoreError> {
        // Поток клипа: файл нового вида записывает его явно, у файла прежнего вида
        // его выводит источник. Старый формат знал один поток на источник, поэтому
        // поток клипа — основной вид источника; несовместимая пара «источник одного
        // вида на дорожке другого» и сегодня отказывает прежней причиной
        // (несовпадение вида дорожки), а не новой причиной про поток.
        let stream = match clip.stream {
            // Поток записан: сборка проверит его против потоков источника.
            Some(stream) => stream,
            // Файл прежнего вида поток не записывал: поток — основной вид источника.
            None => match &clip.content {
                // Медиаклип берёт основной поток своего источника.
                ClipContent::Media(media) => self
                    .media_source(*media)
                    .map(|source| source.kind())
                    // Оборванную ссылку отклонит проверка содержимого ниже.
                    .unwrap_or(MediaKind::Video),
                // Текстовому клипу поток не нужен: значение несущественно.
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Simulation(_)
                | ClipContent::Matter
                | ClipContent::Adjustment
                | ClipContent::Group { .. }
                | ClipContent::Force
                | ClipContent::Compound(_) => MediaKind::Video,
                ClipContent::Instrument(_) => MediaKind::Audio,
            },
        };
        let text_presentation = match &clip.content {
            ClipContent::Text { .. } => Some(Box::new(
                clip.text_presentation
                    .unwrap_or_else(TextPresentation::title),
            )),
            ClipContent::Media(_)
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force
            | ClipContent::Instrument(_)
            | ClipContent::Compound(_) => None,
        };
        // Собираем клип из описания.
        let built = parts::Clip {
            ends: clip.ends,
            blur: clip.blur,
            // Идентификатор остаётся тем, что был записан в файле.
            id: clip.id,
            // Подпись клипа.
            name: clip.name,
            // Содержимое: ссылка на источник или собственный текст.
            content: clip.content,
            // Старый text-клип не имел отдельного presentation: читаем его как title
            // с default style, но media никогда не получает фиктивные text properties.
            text_presentation,
            // Поток источника: записанный или выведенный из вида источника.
            stream,
            // Диапазон на таймлайне проверен при построении интервала.
            timeline: clip.timeline,
            // Точка входа в материал.
            source_start: clip.source_start,
            speed: clip.speed,
            speed_rendering: clip.speed_rendering,
            motion: clip.motion,
            enabled: clip.enabled,
            fades: clip.fades,
            motions: ClipMotions::default(),
            voice_care: VoiceCare::default(),
            // Свойства inspector.
            style: clip.style,
            // Ключи были проверены файловым слоем до сборки документа.
            keyframes: clip.keyframes,
            // Файловый слой сохранил порядок instances; модель не пересортировывает stack.
            effects: clip.effects,
            masks: clip.masks,
            silhouette: clip.silhouette,
            follow: clip.follow,
            belonging: clip.belonging,
            beside: clip.beside,
            matte: clip.matte,
            pins: clip.pins,
            copies: clip.copies,
            physics: clip.physics,
            repaint: clip.repaint,
            outside: clip.outside,
            content_length: clip.content_length,
            steadiness: clip.steadiness,
            frames: clip.frames,
            // Метка связи с другими экземплярами того же материала.
            link,
        };
        let mut built = Clip::from(built);
        // Движение, которое клипу не подходит, в правках не встать не могло бы: файл правили
        // руками. Клип от этого не пропадает.
        built.accept_motions(clip.motions);
        if built.has_own_voice() {
            built.voice_care = clip.voice_care;
        }
        // `ProjectRestore` публичен и может прийти не только из JSON-reader.
        // Повторяем проверку границы здесь, чтобы ни один внешний путь не собрал
        // клип с ключами за его clip-local концом.
        built
            .validate_animation()
            .map_err(|error| RestoreError::ClipRejected(ClipOpError::Keyframe(error)))?;
        Ok(built)
    }

    /// Возвращает графике её виды. Клип, которого в содержимом нет, вид забывает.
    fn restore_looks(
        &mut self,
        compound: CompoundId,
        looks: Vec<LookRestore>,
        claims: &mut Claims,
    ) -> Result<(), RestoreError> {
        let mut restored: Vec<Look> = Vec::with_capacity(looks.len());
        for LookRestore { id, name, clips } in looks {
            // Двух видов с одним номером не различить.
            if restored.iter().any(|known| known.id() == id) {
                continue;
            }
            let mut own = BTreeMap::new();
            for clip in clips {
                claims.note(&clip);
                let id = clip.id;
                own.insert(id, self.build_clip(clip, None)?);
            }
            restored.push(Look::restored(id, name, own));
        }
        self.set_looks(compound, restored);
        Ok(())
    }

    /// Наполняет открытый монтаж: дорожки, клипы, переходы и маркеры.
    fn restore_montage(
        &mut self,
        montage: MontageRestore,
        claims: &mut Claims,
    ) -> Result<(), RestoreError> {
        // Собираем каркас дорожек без клипов: клипы проверяются уже собранным документом.
        let mut tracks = Vec::with_capacity(montage.tracks.len());
        // Проверяем и складываем дорожки с их состоянием.
        for track in &montage.tracks {
            // Номер дорожки обязан быть свободным и ненулевым.
            claim_id(IdKind::Track, track.id.value(), &mut claims.ids)?;
            // Создаём пустую дорожку штатным конструктором.
            let mut built = Track::new(track.id, track.kind, &track.name);
            // Переносим состояние дорожки: видимость, блокировку и звук.
            built.visible = track.visible;
            built.locked = track.locked;
            built.muted = track.muted;
            // У картинки сведения нет: чужое соло на ней заглушило бы весь звук, а снять его негде.
            if track.kind == TrackKind::Audio {
                built.mix = track.mix;
                built.effects = track.effects.clone();
            }
            for effect in built.effects.instances() {
                claim_id(IdKind::Effect, effect.id().value(), &mut claims.ids)?;
            }
            // Дорожки стоят в документе в том порядке, в котором записаны в файле.
            tracks.push(built);
        }
        *self.tracks_mut() = tracks;
        // Проверяем и раскладываем клипы по дорожкам.
        for (index, track) in montage.tracks.into_iter().enumerate() {
            // Вид дорожки нужен для проверки совместимости с материалом клипа.
            let track_kind = track.kind;
            // Разбираем клипы дорожки по одному.
            for clip in track.clips {
                // Номер клипа обязан быть свободным и ненулевым.
                claim_id(IdKind::Clip, clip.id.value(), &mut claims.ids)?;
                claims.note_inner(&clip);
                // Effect instance имеет свой stable ID и не может совпасть ни с клипом, ни с другим effect.
                for mask in clip.masks.masks().iter().chain(clip.silhouette.masks()) {
                    claim_id(IdKind::Mask, mask.id().value(), &mut claims.ids)?;
                }
                for motion in clip.motions.as_slice() {
                    claim_id(IdKind::Motion, motion.id().value(), &mut claims.ids)?;
                }
                for folder in clip.effects.folders() {
                    claim_id(IdKind::EffectFolder, folder.id.value(), &mut claims.ids)?;
                }
                for effect in clip.effects.instances() {
                    claims.claim_effect(effect)?;
                }
                // Метка связи занимает номер в том же пространстве: иначе новая группа
                // могла бы получить номер прежней и склеить несвязанные клипы.
                let mut link = clip.link;
                if let Some(group) = clip.link {
                    // Повтор метки у клипов одной группы — это и есть группа, а не ошибка файла.
                    claim_group_id(group, &mut claims.ids, &mut claims.groups)?;
                    // Участники группы лежат на разных дорожках. Прежние версии нарушали это,
                    // разрезая связанную пару; такой клип открывается без связи, а не
                    // отнимает у пользователя весь проект.
                    let tracks = claims.group_tracks.entry(group.value()).or_default();
                    if !tracks.insert(track.id) {
                        link = None;
                    }
                }
                let built = self.build_clip(clip, link)?;
                // Проверяем содержимое теми же правилами, что и команда вставки клипа.
                self.validate_clip_content(&built)
                    .map_err(RestoreError::ClipRejected)?;
                let seating = self
                    .seating_of(&built)
                    .map_err(RestoreError::ClipRejected)?;
                // Дорожка обязана принимать такой клип.
                if !seating.accepts(track_kind) {
                    // Отказ тот же, что и у команды: причина для пользователя одна.
                    return Err(RestoreError::ClipRejected(ClipOpError::TrackKindMismatch));
                }
                // Кладём клип на дорожку: порядок по времени держит сама дорожка.
                //
                // Пересечение на главной дорожке чтением не отклоняется: это правило правки,
                // а не инвариант документа. Оверлейные дорожки накладывают клипы по смыслу слоя,
                // а файл читается таким, каким был записан.
                self.tracks_mut()[index].insert_clip(built);
            }
        }
        // Переход строится только после всех клипов: boundary проверяет их реальное соседство.
        for transition in montage.transitions {
            claim_id(IdKind::Transition, transition.id.value(), &mut claims.ids)?;
            self.restore_transition(Transition::new(
                transition.id,
                transition.joint,
                transition.duration,
                transition.kind,
            ))
            .map_err(RestoreError::ClipRejected)?;
        }
        // Разбираем маркеры: они стоят в порядке времени и не делят один кадр проекта.
        for marker in montage.markers {
            // Номер маркера обязан быть свободным и ненулевым.
            claim_id(IdKind::Marker, marker.id.value(), &mut claims.ids)?;
            // Отрицательного времени на линейке не существует.
            if marker.at.is_negative() {
                return Err(RestoreError::MarkerRejected(MarkerOpError::NegativeTime));
            }
            // Близкие маркеры законны: их поставили при большей частоте кадров, а потом её понизили. Проект из-за этого
            // обязан открыться. Не бывает только двух маркеров в одной точке.
            if self.markers().iter().any(|other| other.at() == marker.at) {
                return Err(RestoreError::MarkerRejected(
                    MarkerOpError::DuplicateInFrame,
                ));
            }
            // Подпись маркера приводится к тому же виду, что и в команде переименования.
            let name = match marker.name.as_deref() {
                // Подпись из файла нормализуется и проверяется по длине.
                Some(raw) => normalize_marker_name(raw)
                    // Отказ подписи переносим в причину сборки.
                    .map_err(RestoreError::MarkerRejected)?,
                // Маркер без подписи — обычное состояние.
                None => None,
            };
            // Находим место маркера в порядке времени.
            let position = self.marker_position(marker.at);
            // Собираем маркер: подпись ставится там же, где и команда её меняет.
            let mut built = Marker::new(marker.id, marker.at);
            // Запоминаем нормализованную подпись.
            built.set_name(name);
            // Ставим маркер в найденное место.
            self.markers_mut().insert(position, built);
        }
        Ok(())
    }
}

/// Занятые номера: счётчик документа выдаёт номера всем видам объектов сразу.
#[derive(Debug, Default)]
struct Claims {
    ids: HashSet<u64>,
    /// Номера внутри клипов, графики и форматов. Копия клипа носит те же, поэтому повтор здесь норма.
    inner: HashSet<u64>,
    /// Метки связей, которые уже встретились: повтор разрешён только внутри одной группы.
    groups: HashSet<u64>,
    /// Дорожки участников каждой группы: связь соединяет клипы разных дорожек.
    group_tracks: HashMap<u64, HashSet<TrackId>>,
    /// Отметки общих правок: у копий одной правки она одна и та же.
    shares: HashSet<u64>,
}

impl Claims {
    /// Запоминает номера клипа из вида. Почти все они те же, что у самого содержимого, поэтому повтор здесь
    /// норма; важно лишь не выдать их снова.
    fn note(&mut self, clip: &ClipRestore) {
        let effects = clip.effects.instances();
        self.ids.extend(effects.iter().map(|one| one.id().value()));
        let folders = clip.effects.folders();
        self.ids.extend(folders.iter().map(|one| one.id.value()));
        let of_effects = effects.iter().flat_map(|one| one.masks().masks());
        let own = clip.masks.masks().iter().chain(clip.silhouette.masks());
        let masks = own.chain(of_effects);
        self.ids.extend(masks.map(|mask| mask.id().value()));
        let motions = clip.motions.as_slice();
        self.ids.extend(motions.iter().map(|one| one.id().value()));
        self.note_inner(clip);
    }

    /// Запоминает булавки, зоны копий и силы частиц.
    fn note_inner(&mut self, clip: &ClipRestore) {
        let pins = clip.pins.numbers().map(PinNumber::value);
        self.inner.extend(pins);
        let zones = clip.copies.iter().flat_map(Copies::zones);
        self.inner.extend(zones.map(ZoneNumber::value));
        if let ClipContent::Simulation(simulation) = &clip.content {
            self.inner
                .extend(simulation.forces().map(ForceNumber::value));
        }
    }

    /// Запоминает номера из имён видов, форматов и вынесенных ручек.
    fn note_names(&mut self, names: impl Iterator<Item = Id>) {
        self.inner.extend(names.filter_map(IdAllocator::number_in));
    }

    fn claim_effect(&mut self, effect: &EffectInstance) -> Result<(), RestoreError> {
        claim_id(IdKind::Effect, effect.id().value(), &mut self.ids)?;
        for mask in effect.masks().masks() {
            claim_id(IdKind::Mask, mask.id().value(), &mut self.ids)?;
        }
        let share = effect.shared().map(|shared| shared.id.value());
        match share.filter(|share| !self.shares.contains(share)) {
            Some(new) => {
                self.shares.insert(new);
                claim_id(IdKind::SharedEffect, new, &mut self.ids)
            }
            None => Ok(()),
        }
    }
}

// Занять номер за связью клипов: повтор метки у клипов одной группы — норма.
fn claim_group_id(
    // Метка связи, записанная у клипа.
    group: LinkGroupId,
    // Уже занятые номера объектов документа.
    used_ids: &mut HashSet<u64>,
    // Метки связей, которые уже встретились в файле.
    seen_groups: &mut HashSet<u64>,
) -> Result<(), RestoreError> {
    // Числовое значение метки нужно проверкам и счётчику документа.
    let value = group.value();
    // Повтор метки у клипов одной группы и есть эта группа: второй раз номер не занимается.
    if seen_groups.contains(&value) {
        // Метка уже занята этой группой, а не чужим объектом: файл описывает одну связь.
        return Ok(());
    }
    // Номер связи обязан быть свободным и ненулевым, как у любого объекта документа.
    // Иначе метка группы совпала бы с номером клипа, и связь склеила бы посторонние объекты.
    claim_id(IdKind::LinkGroup, value, used_ids)?;
    // Запоминаем метку связи: следующие клипы той же группы пройдут без ошибки.
    seen_groups.insert(value);
    // Номер группы занят.
    Ok(())
}

// Занять номер за объектом: ноль и повтор запрещены.
fn claim_id(kind: IdKind, value: u64, used_ids: &mut HashSet<u64>) -> Result<(), RestoreError> {
    // Ноль зарезервирован: он никогда не был настоящим идентификатором.
    if value == 0 {
        return Err(RestoreError::ZeroId { kind });
    }
    // Повтор номера означает, что два объекта адресуются одинаково.
    if !used_ids.insert(value) {
        return Err(RestoreError::DuplicateId { kind, value });
    }
    // Номер свободен и занят этим объектом.
    Ok(())
}

// Тесты сборки документа из описания.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем точную дробь для скорости.
    use crate::model::rational::Rational;

    // Готовим описание источника длительностью в двадцать секунд.
    fn source_restore(id: u64) -> SourceRestore {
        // Собираем источник с заданным номером.
        SourceRestore {
            // Номер источника приходит из файла.
            id: MediaId::from_value(id),
            // Имя источника видно в библиотеке.
            name: "clip.mp4".to_string(),
            // Источник — видео.
            kind: MediaKind::Video,
            // Видеофайл несёт один поток.
            streams: Some(MediaStreams::only(MediaKind::Video)),
            // Длительность двадцать секунд.
            duration: Time::try_from_secs_f64(20.0).unwrap(),
            // Тестовый source не притворяется, что разбор подтвердил размер кадра.
            frame_size: None,
            frame_rate: None,
            color: Default::default(),
            still: false,
            // Путь запишем отдельным тестом.
            corrections: Default::default(),
            asset_path: None,
            content: [None; 2],
        }
    }

    // Готовим описание клипа на заданном отрезке таймлайна.
    fn clip_restore(id: u64, source: u64, start_secs: f64, end_secs: f64) -> ClipRestore {
        // Собираем описание медиаклипа.
        ClipRestore {
            ends: Default::default(),
            blur: Default::default(),
            // Номер клипа приходит из файла.
            id: ClipId::from_value(id),
            // Подпись клипа.
            name: "clip".to_string(),
            // Ссылка на источник материала.
            content: ClipContent::Media(MediaId::from_value(source)),
            // Медиаклип не имеет text presentation.
            text_presentation: None,
            // Клип берёт видеопоток источника.
            stream: Some(MediaKind::Video),
            // Диапазон на таймлайне: полуоткрытый интервал.
            timeline: TimeRange::new(
                Time::try_from_secs_f64(start_secs).unwrap(),
                Time::try_from_secs_f64(end_secs).unwrap(),
            )
            .unwrap(),
            // Материал начинается с начала источника.
            source_start: Time::ZERO,
            // Обычная скорость.
            speed: crate::model::project::Speed::NORMAL.into(),
            speed_rendering: Default::default(),
            motion: Default::default(),
            enabled: true,
            fades: Default::default(),
            motions: Default::default(),
            voice_care: Default::default(),
            steadiness: None,
            frames: FramePlaces::default(),
            // Свойства по умолчанию.
            style: ClipStyle::default(),
            // Тестовый клип без анимации хранит только постоянный style.
            keyframes: ClipKeyframes::default(),
            // Тестовый клип не содержит effects.
            effects: crate::model::creative::EffectStack::default(),
            masks: crate::model::mask::MaskStack::default(),
            silhouette: crate::model::mask::MaskStack::default(),
            follow: None,
            belonging: None,
            beside: None,
            matte: None,
            pins: Pins::default(),
            copies: None,
            physics: None,
            repaint: Repaint::default(),
            outside: OutsideChoices::default(),
            content_length: None,
            // Клип описания ни с чем не связан.
            link: None,
        }
    }

    // Готовим описание дорожки с одним клипом.
    fn track_restore(
        // Номер дорожки.
        track_id: u64,
        // Подпись дорожки.
        name: &str,
        // Номер клипа дорожки.
        clip_id: u64,
        // Начало клипа в секундах.
        start_secs: f64,
        // Конец клипа в секундах.
        end_secs: f64,
    ) -> TrackRestore {
        // Собираем описание видеодорожки с одним клипом.
        TrackRestore {
            // Номер дорожки из теста.
            id: TrackId::from_value(track_id),
            // Видеодорожка принимает видеоматериал.
            kind: TrackKind::Video,
            // Подпись дорожки.
            name: name.to_string(),
            // Дорожка видима.
            visible: true,
            // Правки разрешены.
            locked: false,
            // Звук дорожки включён.
            muted: false,
            mix: Default::default(),
            effects: Default::default(),
            // Один клип на дорожке.
            clips: vec![clip_restore(clip_id, 1, start_secs, end_secs)],
        }
    }

    // Готовим описание маркера: имя есть только там, где оно проверяется.
    fn marker_restore(id: u64, at: Time) -> MarkerRestore {
        // Собираем описание маркера без подписи.
        MarkerRestore {
            // Номер маркера приходит из файла.
            id: MarkerId::from_value(id),
            // Время маркера на общей линейке.
            at,
            // Подписи у маркера нет.
            name: None,
        }
    }

    // Готовим описание полного документа: один источник, одна видеодорожка с одним клипом.
    fn minimal_restore() -> ProjectRestore {
        // Собираем описание из трёх частей.
        ProjectRestore {
            // Настройки проекта по умолчанию.
            settings: ProjectSettings::default(),
            formats: Formats::default(),
            // Один источник.
            sources: vec![source_restore(1)],
            // Одна дорожка с клипом.
            montage: MontageRestore {
                tracks: vec![TrackRestore {
                    // Номер дорожки.
                    id: TrackId::from_value(2),
                    // Видеодорожка принимает видеоматериал.
                    kind: TrackKind::Video,
                    // Подпись дорожки.
                    name: "V1".to_string(),
                    // Дорожка видима.
                    visible: true,
                    // Правки разрешены.
                    locked: false,
                    // Звук дорожки включён.
                    muted: false,
                    mix: Default::default(),
                    effects: Default::default(),
                    // Один клип на дорожке.
                    clips: vec![clip_restore(3, 1, 0.0, 5.0)],
                }],
                // Маркеров нет.
                markers: Vec::new(),
                // Переходов нет.
                transitions: Vec::new(),
            },
            compounds: Vec::new(),
            speech_fixes: Vec::new(),
            objects: Vec::new(),
            tables: Vec::new(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            music: Music::default(),
            next_number: None,
        }
    }

    // Проверяем, что метка связи не может занять номер объекта документа.
    //
    // Метки групп живут в том же пространстве номеров, что и объекты: иначе связь одного
    // материала склеила бы посторонние клипы, чьи номера совпали с меткой.
    #[test]
    // Тест коллизии метки связи с номером объекта.
    fn group_id_matching_an_object_id_is_rejected() {
        // Описание с одним клипом.
        let mut parts = minimal_restore();
        // Метка связи повторяет номер клипа: так файл связал бы группу с чужим объектом.
        parts.montage.tracks[0].clips[0].link = Some(LinkGroupId::from_value(3));
        // Сборка обязана отказать, назвав вид объекта и номер.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::DuplicateId {
                kind: IdKind::LinkGroup,
                value: 3,
            })
        );
    }

    // Проверяем, что два клипа одной группы делят одну метку без ошибки.
    #[test]
    // Тест повторной метки внутри группы.
    fn one_group_may_repeat_its_label() {
        // Описание со вторым клипом на второй дорожке.
        let mut parts = minimal_restore();
        // Вторая видеодорожка нужна второму клипу: связь соединяет разные дорожки.
        parts.montage.tracks.push(TrackRestore {
            // Номер дорожки.
            id: TrackId::from_value(4),
            // Видеодорожка принимает видеоматериал.
            kind: TrackKind::Video,
            // Подпись дорожки.
            name: "V2".to_string(),
            // Дорожка видима.
            visible: true,
            // Правки разрешены.
            locked: false,
            // Звук дорожки включён.
            muted: false,
            mix: Default::default(),
            effects: Default::default(),
            // Один клип на дорожке.
            clips: vec![clip_restore(5, 1, 6.0, 8.0)],
        });
        // Оба клипа получают одну метку группы: это и есть связь, а не ошибка файла.
        parts.montage.tracks[0].clips[0].link = Some(LinkGroupId::from_value(9));
        parts.montage.tracks[1].clips[0].link = Some(LinkGroupId::from_value(9));
        // Документ собирается.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Оба клипа видят друг друга участниками связи.
        assert_eq!(
            project.linked_partners(ClipId::from_value(3)),
            vec![ClipId::from_value(5)]
        );
        // Нулевая метка связи отклоняется: ноль не был настоящим номером.
        let mut zero = minimal_restore();
        zero.montage.tracks[0].clips[0].link = Some(LinkGroupId::from_value(0));
        assert_eq!(
            Project::restore(zero),
            Err(RestoreError::ZeroId {
                kind: IdKind::LinkGroup,
            })
        );
    }

    /// Прежние версии после разреза оставляли обе половины в одной группе: такой проект
    /// обязан открыться, а повторный участник дорожки теряет связь.
    #[test]
    fn second_member_of_a_group_on_one_track_opens_unlinked() {
        // Описание с тремя клипами: один на первой дорожке и два на второй.
        let mut parts = minimal_restore();
        // Вторая дорожка несёт двух участников группы.
        parts
            .montage
            .tracks
            .push(track_restore(4, "V2", 5, 6.0, 8.0));
        // Второй клип второй дорожки встаёт следом за первым.
        parts.montage.tracks[1]
            .clips
            .push(clip_restore(6, 1, 10.0, 12.0));
        // Метку получают все три клипа: один на первой дорожке и два на второй.
        parts.montage.tracks[0].clips[0].link = Some(LinkGroupId::from_value(11));
        parts.montage.tracks[1].clips[0].link = Some(LinkGroupId::from_value(11));
        parts.montage.tracks[1].clips[1].link = Some(LinkGroupId::from_value(11));
        let project = Project::restore(parts).expect("проект открывается");
        let links: Vec<_> = project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .map(|clip| clip.link().is_some())
            .collect();
        assert_eq!(links, [true, true, false]);
    }

    // Проверяем, что группа из одного участника допустима.
    //
    // Одинокий участник остаётся после снятия связи или удаления второго клипа пары:
    // это нормальное состояние документа, а не повреждение файла.
    #[test]
    // Тест одиночного участника связи.
    fn single_member_group_is_allowed() {
        // Описание с одним клипом, помеченным группой.
        let mut parts = minimal_restore();
        // Метка группы у единственного клипа.
        parts.montage.tracks[0].clips[0].link = Some(LinkGroupId::from_value(9));
        // Документ собирается.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Партнёров у клипа нет: связь ведёт себя как отсутствие связи.
        assert!(project.linked_partners(ClipId::from_value(3)).is_empty());
    }

    // Проверяем, что полное описание собирается в документ.
    #[test]
    // Тест успешной сборки.
    fn complete_description_builds_document() {
        // Собираем документ из корректного описания.
        let project = Project::restore(minimal_restore()).expect("описание должно собраться");
        // Документ знает свой источник.
        assert!(project.media_source(MediaId::from_value(1)).is_some());
        // Клип оказался на дорожке.
        assert_eq!(project.clip_count(), 1);
        // Длительность последовательности считается по клипу.
        assert_eq!(
            project.content_duration(),
            Time::try_from_secs_f64(5.0).unwrap()
        );
        // Идентификатор клипа сохранён из файла.
        assert!(project.clip(ClipId::from_value(3)).is_some());
    }

    // Проверяем, что путь к файлу материала переносится в документ.
    #[test]
    // Тест пути источника.
    fn asset_path_survives_reading() {
        // Описываем источник вместе с путём к файлу.
        let mut parts = minimal_restore();
        // Записываем путь в описание.
        parts.sources[0].asset_path = Some("/media/clip.mp4".to_string());
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Путь сохранён в источнике.
        assert_eq!(
            project
                .media_source(MediaId::from_value(1))
                .unwrap()
                .asset_path(),
            Some("/media/clip.mp4")
        );
    }

    // Проверяем, что пустой путь не превращается молча в отсутствие пути.
    #[test]
    // Тест пустого пути.
    fn empty_asset_path_is_rejected() {
        // Описываем источник с пустым путём.
        let mut parts = minimal_restore();
        // Путь состоит из пробелов: файла за ним нет.
        parts.sources[0].asset_path = Some("   ".to_string());
        // Сборка обязана отказать с причиной модели.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::SourceRejected(ModelError::EmptyAssetPath))
        );
    }

    // Проверяем, что повтор номера отклоняется.
    #[test]
    // Тест повторяющихся идентификаторов.
    fn duplicate_ids_are_rejected() {
        // Дорожка и клип претендуют на один номер.
        let mut parts = minimal_restore();
        // Ставим клипу номер дорожки.
        parts.montage.tracks[0].clips[0].id = ClipId::from_value(2);
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::DuplicateId {
                kind: IdKind::Clip,
                value: 2,
            })
        );
        // Второй источник с тем же номером тоже недопустим.
        let mut parts = minimal_restore();
        // Добавляем источник-двойник.
        parts.sources.push(source_restore(1));
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::DuplicateId {
                kind: IdKind::MediaSource,
                value: 1,
            })
        );
    }

    // Проверяем, что нулевой номер отклоняется.
    #[test]
    // Тест нулевого идентификатора.
    fn zero_id_is_rejected() {
        // Описываем дорожку с нулевым номером.
        let mut parts = minimal_restore();
        // Ноль не выдаётся документом.
        parts.montage.tracks[0].id = TrackId::from_value(0);
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ZeroId {
                kind: IdKind::Track,
            })
        );
    }

    // Проверяем, что ссылка на отсутствующий источник отклоняется.
    #[test]
    // Тест оборванной ссылки.
    fn dangling_media_reference_is_rejected() {
        // Клип ссылается на источник, которого нет в описании.
        let mut parts = minimal_restore();
        // Меняем ссылку клипа на несуществующий источник.
        parts.montage.tracks[0].clips[0].content = ClipContent::Media(MediaId::from_value(77));
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(ClipOpError::MediaSourceNotFound))
        );
    }

    // Проверяем, что клип не может забрать из источника больше, чем в нём есть.
    #[test]
    // Тест диапазона за пределами материала.
    fn source_range_beyond_media_is_rejected() {
        // Источник длится двадцать секунд, клип просит сорок.
        let mut parts = minimal_restore();
        // Диапазон клипа выходит за материал.
        parts.montage.tracks[0].clips[0] = clip_restore(3, 1, 0.0, 40.0);
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(
                ClipOpError::SourceRangeExceedsMedia
            ))
        );
    }

    // Проверяем, что у файла прежнего вида поток выводится из вида источника.
    #[test]
    // Тест вывода потока для старого файла.
    fn legacy_file_derives_stream_from_the_source_kind() {
        // Источник набора — чистый звук, дорожка звуковая, клип поток не записывает:
        // это файл прежнего вида, где у источника был ровно один поток.
        let mut parts = minimal_restore();
        // Источник становится звуковым вместе со своим единственным потоком.
        parts.sources[0].kind = MediaKind::Audio;
        parts.sources[0].streams = Some(MediaStreams::only(MediaKind::Audio));
        // Дорожка звуковая, клип поток не записывает.
        parts.montage.tracks[0].kind = TrackKind::Audio;
        parts.montage.tracks[0].clips[0].stream = None;
        // Сборка выводит поток из вида источника.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Клип звукового источника берёт волну.
        assert_eq!(project.tracks()[0].clips()[0].stream(), MediaKind::Audio);
    }

    // Проверяем, что у файла прежнего вида несовместимая дорожка отказывает прежней причиной.
    #[test]
    // Тест сохранённой причины отказа для старого файла.
    fn legacy_wrong_track_keeps_the_old_reason() {
        // Видеоисточник на звуковой дорожке: старый формат отвергал это несовпадением вида
        // дорожки, и новая проверка потока не должна подменять эту причину.
        let mut parts = minimal_restore();
        // Дорожка становится звуковой, клип поток не записывает.
        parts.montage.tracks[0].kind = TrackKind::Audio;
        parts.montage.tracks[0].clips[0].stream = None;
        // Сборка обязана отказать с прежней причиной, а не новой причиной про поток.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(ClipOpError::TrackKindMismatch))
        );
    }

    // Проверяем, что записанный поток, которого нет в источнике, отклоняется.
    #[test]
    // Тест чужого потока в файле.
    fn written_stream_missing_from_source_is_rejected() {
        // Источник набора — чистое видео.
        let mut parts = minimal_restore();
        // Клип просит звук, которого в источнике нет.
        parts.montage.tracks[0].clips[0].stream = Some(MediaKind::Audio);
        // Сборка обязана отказать с причиной потока.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(ClipOpError::StreamNotInSource))
        );
    }

    // Проверяем, что текст не встаёт на видеодорожку.
    #[test]
    // Тест несовместимого вида содержимого.
    fn text_clip_on_video_track_is_rejected() {
        // Текстовый клип на видеодорожке смысла не имеет.
        let mut parts = minimal_restore();
        // Заменяем содержимое клипа на текст.
        parts.montage.tracks[0].clips[0].content = ClipContent::Text {
            // Текст проекта.
            text: "hello".to_string(),
        };
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::ClipRejected(ClipOpError::TrackKindMismatch))
        );
    }

    // Проверяем, что порядок клипов восстанавливается по времени, а не по порядку в файле.
    #[test]
    // Тест порядка клипов.
    fn clips_are_sorted_by_time() {
        // В файле клипы идут в обратном порядке.
        let mut parts = minimal_restore();
        // Второй клип начинается раньше первого.
        parts.montage.tracks[0].clips = vec![
            // Поздний клип записан первым.
            clip_restore(3, 1, 10.0, 15.0),
            // Ранний клип записан вторым.
            clip_restore(4, 1, 0.0, 5.0),
        ];
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Дорожка держит порядок по времени.
        let starts: Vec<i64> = project.tracks()[0]
            .clips()
            .iter()
            .map(|clip| clip.start().ticks())
            .collect();
        // Ранний клип стоит первым.
        assert_eq!(
            starts,
            vec![
                Time::ZERO.ticks(),
                Time::try_from_secs_f64(10.0).unwrap().ticks(),
            ]
        );
    }

    // Проверяем, что два маркера в одной точке отклоняются.
    #[test]
    // Тест маркеров одной точки.
    fn markers_at_one_moment_are_rejected() {
        // Два маркера неразличимы.
        let mut parts = minimal_restore();
        // Оба маркера стоят в нуле.
        parts.montage.markers = vec![
            // Первый маркер в нуле.
            marker_restore(10, Time::ZERO),
            // Второй маркер там же.
            marker_restore(11, Time::ZERO),
        ];
        // Сборка обязана отказать.
        assert_eq!(
            Project::restore(parts),
            Err(RestoreError::MarkerRejected(
                MarkerOpError::DuplicateInFrame
            ))
        );
    }

    // Проверяем, что маркеры восстанавливаются в порядке времени.
    #[test]
    // Тест порядка маркеров.
    fn markers_keep_time_order() {
        // В файле маркеры идут в обратном порядке.
        let mut parts = minimal_restore();
        // Поздний маркер записан первым.
        parts.montage.markers = vec![
            // Маркер на пятой секунде.
            marker_restore(10, Time::try_from_secs_f64(5.0).unwrap()),
            // Маркер на второй секунде.
            marker_restore(11, Time::try_from_secs_f64(2.0).unwrap()),
        ];
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Линейка держит порядок по времени.
        let times: Vec<i64> = project.markers().iter().map(|m| m.at().ticks()).collect();
        // Первым идёт ранний маркер.
        assert_eq!(
            times,
            vec![
                Time::try_from_secs_f64(2.0).unwrap().ticks(),
                Time::try_from_secs_f64(5.0).unwrap().ticks(),
            ]
        );
    }

    // Проверяем, что состояние дорожки переносится из файла.
    #[test]
    // Тест состояния дорожки.
    fn track_state_survives_reading() {
        // Дорожка записана скрытой, заблокированной и приглушённой.
        let mut parts = minimal_restore();
        // Ставим все три признака.
        parts.montage.tracks[0].visible = false;
        parts.montage.tracks[0].locked = true;
        parts.montage.tracks[0].muted = true;
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Признаки дошли до документа.
        assert!(!project.tracks()[0].visible());
        assert!(project.tracks()[0].locked());
        assert!(project.tracks()[0].muted());
    }

    // Проверяем, что после чтения новые объекты получают свободные номера.
    #[test]
    // Тест продолжения нумерации.
    fn allocator_continues_after_loaded_ids() {
        // В описании заняты номера 1, 2 и 3.
        let parts = minimal_restore();
        // Собираем документ.
        let mut project = Project::restore(parts).expect("описание должно собраться");
        // Добавляем дорожку: её номер обязан быть свободным.
        let new_track = project.add_track(TrackKind::Audio, "A1");
        // Новый номер больше всех, что были в файле.
        assert!(new_track.value() > 3);
        // Новый источник тоже получает свободный номер.
        let new_source = project
            .add_media_source(
                "music.wav",
                MediaKind::Audio,
                Time::try_from_secs_f64(3.0).unwrap(),
            )
            .expect("источник должен добавиться");
        // Номер не повторяет занятые значения.
        assert!(new_source.value() > new_track.value());
    }

    // Проверяем, что скорость и стиль клипа переносятся без изменений.
    #[test]
    // Тест свойств клипа.
    fn clip_speed_and_style_survive_reading() {
        // Клип записан со скоростью два и своим стилем.
        let mut parts = minimal_restore();
        // Ставим скорость два.
        parts.montage.tracks[0].clips[0].speed = crate::model::project::Speed::from_multiplier(2.0)
            .unwrap()
            .into();
        // Ставим заметный стиль.
        parts.montage.tracks[0].clips[0].style.opacity = 42.0;
        // Собираем документ.
        let project = Project::restore(parts).expect("описание должно собраться");
        // Находим клип в документе.
        let clip = project
            .clip(ClipId::from_value(3))
            .expect("клип должен быть");
        // Скорость сохранилась как точная дробь.
        assert_eq!(clip.speed().first().ratio(), Rational::whole(2));
        // Свойство стиля сохранилось.
        assert_eq!(clip.style().opacity, 42.0);
    }
}
