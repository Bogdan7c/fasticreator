//! Перевод снимка документа в таймлайн движка: единицы, порядок слоёв, эффекты, переходы.
pub(crate) mod copies;
mod dust_air;
mod dust_neighbours;
pub(super) mod fall;
mod falls;
#[cfg(test)]
pub(crate) use falls::Falls;
pub(crate) mod knocks;
mod matter;
pub(crate) mod music;
mod picture;
mod pins;
mod silhouette;
mod simulations;
mod sound_path;

pub(super) use dust_air::Air;

use super::parts::parts_of;
use super::plan::{
    MontagePlan, PlaybackPlan, PlaybackTrack,
    track::{PlaybackClip, SelectedStream},
};
use super::shelves::Shelves;
use super::sound_graphs::SoundGraphs;
use super::{
    automation::SoundAutomation, cutouts::Footage, effect_permits::EffectPermits, effects,
    frame_look::FrameLook, masks::Moment, motion,
};
use crate::model::detail::{DetailQuality, DetailSize};
use crate::model::source_color::SourceColor;
use crate::model::{
    creative::{self, EffectInstance, EffectStack, StackPart},
    ids::{ClipId, CompoundId, MediaId},
    media::MediaKind,
    project::{ClipContent, ClipMotion},
    settings::{AudioSettings, FrameSize, ProjectSettings},
    speed_curve::{self, SoundPitch},
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use media_engine::timeline::AudioEffect;
use media_engine::{
    denoise::NoiseCleaning,
    detail::{self, DetailLook, Detailing},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::*,
};
use picture::MontagePicture;
pub(crate) use silhouette::silhouette_timeline;
use sound_path::{Piece, SoundPath, Studio, has_nodes, sound_path};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    fmt::{Debug, Formatter},
    path::PathBuf,
    sync::Arc,
};

/// Движок сводит моно и стерео. Старый проект мог попросить больше — получит стерео.
const MOST_CHANNELS: u16 = 2;

/// Тики документа и движка совпадают, поэтому перевод точный.
pub const fn to_media_time(at: Time) -> MediaTime {
    MediaTime::from_ticks(at.ticks())
}

pub const fn to_project_time(at: MediaTime) -> Time {
    Time::from_ticks(at.ticks())
}

pub(super) fn to_media_range(range: TimeRange) -> MediaRange {
    MediaRange::new(to_media_time(range.start()), to_media_time(range.end()))
}

/// Собирает таймлайн движка. `offline` — материалы, чьих файлов сейчас нет на месте.
pub fn build_timeline(
    plan: &PlaybackPlan,
    offline: &HashSet<MediaId>,
    automation: &SoundAutomation,
    shelves: &Shelves,
    permits: &EffectPermits,
) -> Timeline {
    let materials = Materials::new(plan, offline, automation, shelves, permits);
    open_timeline(plan, &materials)
}

/// Он же в другом виде, см. [`FrameLook`]. Звука в видах не слушают.
pub(super) fn build_timeline_in(
    look: FrameLook,
    plan: &PlaybackPlan,
    offline: &HashSet<MediaId>,
    shelves: &Shelves,
    permits: &EffectPermits,
) -> Timeline {
    let automation = SoundAutomation::default();
    let mut materials = Materials::new(plan, offline, &automation, shelves, permits);
    materials.look = look;
    open_timeline(plan, &materials)
}

/// Монтаж из одного клипа с инструментом, см. [`music::alone`]. `None` — играть нечего.
pub(super) fn instrument_alone(clip: &PlaybackClip, graphs: &SoundGraphs) -> Option<Timeline> {
    let format = AudioFormat {
        sample_rate: AudioSettings::default().sample_rate_hz(),
        channels: MOST_CHANNELS,
    };
    let sound = music::alone(clip, Studio { graphs, format })?;
    // Картинки здесь нет, и кадра никто не спросит.
    let empty = MontagePlan::default();
    let nothing = PixelSize {
        width: 0,
        height: 0,
    };
    Some(Timeline {
        canvas: nothing,
        material_frame: nothing,
        frame_rate: FrameRate {
            numerator: 1,
            denominator: 1,
        },
        audio: format,
        duration: sound.range.end,
        after_end: empty.after_end(),
        visual_tracks: Vec::new(),
        felt_tracks: Vec::new(),
        audio_tracks: Vec::new(),
        master: MasterOutput::default(),
        audio_clips: vec![sound],
        audio_layers: Vec::new(),
        contents: Default::default(),
        echoes: Vec::new(),
    })
}

/// Собирает таймлайны один за другим, пока монтаж правят. Составной клип, который не изменился,
/// отдаётся тем же объектом: движок продолжает его звук и картинку с того же места.
#[derive(Default)]
pub struct TimelineBuilder {
    previous: Option<Built>,
    /// Какими файлы были в прошлых сборках.
    contents: SeenContents,
}

/// Файл материала и то, чем его проявлять.
#[derive(Clone, PartialEq)]
struct SourceFile {
    path: PathBuf,
    color: SourceColor,
    /// Стороны кадра. `None` — картинки в файле нет.
    sides: Option<[f64; 2]>,
    /// Снимок: форму ему может дать его прозрачность.
    is_still: bool,
    /// Номер содержимого: переписанный под прежним именем файл — другой.
    content: u64,
}

/// Прошлая сборка.
struct Built {
    plan: Arc<PlaybackPlan>,
    files: HashMap<MediaId, SourceFile>,
    automation: Arc<SoundAutomation>,
    /// Проверенный эффект обязан появиться и внутри составного клипа.
    permits: EffectPermits,
    montages: HashMap<CompoundId, Arc<Timeline>>,
    dressed: DressedMontages,
    /// Удары ещё считались: звуков в этой сборке не хватает.
    awaits_hits: bool,
    /// Какие графы звука были тогда готовы.
    graphs_edition: u64,
}

/// Собственное содержимое копий по номеру клипа. Внутри вложенной графики клип с одним номером бывает
/// одет по-разному, поэтому рядом лежит и сам клип.
type DressedMontages = HashMap<ClipId, Vec<(PlaybackClip, Arc<Timeline>)>>;

impl TimelineBuilder {
    /// Другой вид монтажа, который только что собран. Вид меняет эффекты самих клипов, поэтому
    /// содержимое составных клипов берётся готовым.
    pub fn build_look(
        &self,
        look: FrameLook,
        permits: &EffectPermits,
        offline: &HashSet<MediaId>,
        shelves: &Shelves,
    ) -> Option<Timeline> {
        let built = self.previous.as_ref()?;
        let mut materials =
            Materials::new(&built.plan, offline, &built.automation, shelves, permits);
        materials.montages = RefCell::new(built.montages.clone());
        materials.dressed = RefCell::new(built.dressed.clone());
        materials.look = look;
        materials.hurries = true;
        Some(open_timeline(&built.plan, &materials))
    }

    /// Доспело ли то, чего не хватало последней сборке: удары, которые физика ещё считала, или графы звука, за которые
    /// до сих пор играл процессор.
    pub fn is_outdated(&self, shelves: &Shelves) -> bool {
        self.previous.as_ref().is_some_and(|built| {
            built.graphs_edition != shelves.sounds.edition()
                || built.awaits_hits && !knocks::awaits(&built.plan)
        })
    }

    pub fn build(
        &mut self,
        plan: &Arc<PlaybackPlan>,
        offline: &HashSet<MediaId>,
        automation: &Arc<SoundAutomation>,
        shelves: &Shelves,
        permits: &EffectPermits,
    ) -> Timeline {
        let mut materials = Materials::new(plan, offline, automation, shelves, permits);
        materials.hurries = true;
        if !self.contents.replaced(&materials.contents).is_empty() {
            shelves.forget_files();
        }
        // Спрашивают до сборки: граф, который доспеет посреди неё, и удары, которые в это время досчитаются, соберут следующей.
        let graphs_edition = shelves.sounds.edition();
        let awaits_hits = knocks::awaits(plan);
        materials.previous = self.previous.take().filter(|previous| {
            !previous.awaits_hits
                && previous.graphs_edition == graphs_edition
                && previous.permits == *permits
                && previous.suits(plan, &materials.files)
        });
        let timeline = open_timeline(plan, &materials);
        self.previous = Some(Built {
            plan: plan.clone(),
            files: materials.files,
            automation: automation.clone(),
            permits: permits.clone(),
            montages: materials.montages.into_inner(),
            dressed: materials.dressed.into_inner(),
            awaits_hits,
            graphs_edition,
        });
        timeline
    }
}

impl Built {
    /// Те же файлы и их профили, кадр и формат звука. Громкость общего выхода составных клипов не касается.
    fn suits(&self, plan: &PlaybackPlan, files: &HashMap<MediaId, SourceFile>) -> bool {
        let format = |plan: &PlaybackPlan| {
            let settings = plan.settings();
            (
                settings.material_frame(),
                settings.frame_rate(),
                settings.audio().with_output_of(AudioSettings::default()),
            )
        };
        self.files == *files && format(&self.plan) == format(plan)
    }
}

/// Открытый монтаж. Общий выход у проекта один, поэтому вложенные его не получают.
fn open_timeline(plan: &PlaybackPlan, materials: &Materials<'_>) -> Timeline {
    Timeline {
        master: MasterOutput {
            gain: plan.settings().audio().master().gain(),
            ceiling: plan.settings().audio().ceiling().gain(),
        },
        ..montage_timeline(
            plan,
            plan.montage(),
            plan.settings().frame_size(),
            plan.settings().material_frame(),
            materials,
        )
    }
}

fn pixels(frame: FrameSize) -> PixelSize {
    PixelSize {
        width: frame.width(),
        height: frame.height(),
    }
}

/// Один монтаж с кадром `frame`: открытый или вложенный. Снятое вписано в `material_frame`. Частота и звук у них общие — проектные.
fn montage_timeline(
    plan: &PlaybackPlan,
    montage: &MontagePlan,
    frame: FrameSize,
    material_frame: FrameSize,
    materials: &Materials<'_>,
) -> Timeline {
    let settings = plan.settings();
    let rate = settings.frame_rate().ratio();
    let transitions = Transitions::new(montage);
    let seams = Seams::of(montage);
    let picture = MontagePicture::new(montage, materials, &transitions);
    Timeline {
        canvas: pixels(frame),
        material_frame: pixels(material_frame),
        frame_rate: FrameRate {
            numerator: u32::try_from(rate.numerator()).unwrap_or(u32::MAX),
            denominator: u32::try_from(rate.denominator()).unwrap_or(u32::MAX),
        },
        audio: materials.audio_format(),
        duration: to_media_time(montage.duration()),
        after_end: montage.after_end(),
        visual_tracks: picture.tracks(),
        felt_tracks: picture.felt_tracks(),
        audio_tracks: audio_tracks(montage, materials).collect(),
        master: MasterOutput::default(),
        // Клипы молчащей дорожки остаются: выключить звук посреди волны без щелчка движок может,
        // только пока дорожка у него есть. Читать её файлы он при этом не станет.
        audio_clips: sounding_clips(montage, |_| true)
            // У стоп-кадра звука нет: время в нём стоит.
            .filter(|(_, clip)| clip.motion() != ClipMotion::Hold)
            .filter_map(|(height, clip)| audio_clip(height, clip, materials, &transitions, &seams))
            .chain(music::instruments(montage, materials, &transitions))
            .chain(knocks::knocks(
                montage,
                materials,
                montage.audio().tracks().len(),
            ))
            .collect(),
        audio_layers: sounding_clips(montage, PlaybackTrack::contributes_to_output)
            .filter_map(|(height, clip)| audio_layer(height, clip, materials))
            .collect(),
        contents: materials.contents.clone(),
        echoes: knocks::echoes(montage, materials, &picture.world)
            .chain(music::echoes(
                montage,
                materials,
                &transitions,
                &picture.world,
            ))
            .collect(),
    }
}

/// Сколько каналов сводит движок.
pub(crate) fn sound_channels(settings: ProjectSettings) -> u16 {
    settings.audio().channels().min(MOST_CHANNELS)
}

/// Звуковые дорожки и их высота, считая снизу.
fn tracks_from_below(montage: &MontagePlan) -> impl Iterator<Item = (usize, &PlaybackTrack)> {
    montage.audio().tracks().iter().rev().enumerate()
}

fn audio_tracks(
    montage: &MontagePlan,
    materials: &Materials<'_>,
) -> impl Iterator<Item = AudioTrack> {
    tracks_from_below(montage).map(move |(height, track)| AudioTrack {
        id: track.id().value(),
        height,
        gain: if track.clips_are_heard() {
            track.mix().volume.gain()
        } else {
            0.0
        },
        balance: Balance::new(f32::from(track.mix().balance.percent()) / 100.0),
        effects: track_effects(track, montage, materials),
        automation: materials.automation.ducking(track.id()),
    })
}

/// Ручки эффектов дорожки во времени не меняются.
fn track_effects(
    track: &PlaybackTrack,
    montage: &MontagePlan,
    materials: &Materials<'_>,
) -> Effects<AudioEffect> {
    if has_nodes(track.effects())
        && let Ok(within) = TimeRange::new(Time::ZERO, montage.duration())
    {
        let piece = Piece {
            within,
            effects: track.effects(),
        };
        if let Some(path) = sound_path(None, &[piece], &[], materials.studio()) {
            return path.effects;
        }
    }
    working_effects(track.effects(), |effect| {
        effects::audio_effect(effect, Time::ZERO)
    })
    .into()
}

/// Чем для движка становятся эффекты, которые работают рядом.
pub(super) trait SideBySide: Sized {
    fn side_by_side(together: Vec<Self>) -> Vec<Self>;
}

impl SideBySide for MaskedEffect {
    fn side_by_side(together: Vec<Self>) -> Vec<Self> {
        // Одному складываться не с чем: лишние проходы ни к чему.
        if together.len() < 2 {
            return together;
        }
        vec![VideoEffect::SideBySide(together).into()]
    }
}

/// Звук идёт через эффекты только по очереди: другого порядка модель ему и не даёт.
impl SideBySide for AudioEffect {
    fn side_by_side(together: Vec<Self>) -> Vec<Self> {
        together
    }
}

/// Работающие эффекты стека, которые понимает `translate`.
fn working_effects<E: SideBySide>(
    stack: &EffectStack,
    translate: impl Fn(&EffectInstance) -> Option<E>,
) -> Vec<E> {
    let parts = stack.working().into_iter();
    parts
        .flat_map(|part| match part {
            StackPart::Single(effect) => translate(effect).into_iter().collect(),
            StackPart::SideBySide(together) => {
                E::side_by_side(together.into_iter().filter_map(&translate).collect())
            }
        })
        .collect()
}

/// Включённые клипы дорожек, отобранных `is_heard`, и высота их дорожки.
fn sounding_clips(
    montage: &MontagePlan,
    is_heard: fn(&PlaybackTrack) -> bool,
) -> impl Iterator<Item = (usize, &PlaybackClip)> {
    tracks_from_below(montage)
        .filter(move |(_, track)| is_heard(track))
        .flat_map(|(height, track)| track.clips().iter().map(move |clip| (height, clip)))
        .filter(|(_, clip)| clip.enabled())
}

/// Из чего сделаны клипы: файлы и собранные составные клипы.
struct Materials<'plan> {
    plan: &'plan PlaybackPlan,
    /// Файл каждого материала. Недоступные материалы сюда не попадают.
    files: HashMap<MediaId, SourceFile>,
    /// Какими стоят эти файлы.
    contents: FileContents,
    automation: &'plan SoundAutomation,
    /// Где лежит посчитанное впрок.
    shelves: &'plan Shelves,
    /// Какие эффекты проверены.
    permits: &'plan EffectPermits,
    /// Каждый составной клип собирается один раз, сколько бы копий его ни показывало.
    montages: RefCell<HashMap<CompoundId, Arc<Timeline>>>,
    dressed: RefCell<DressedMontages>,
    /// Прошлая сборка, из которой можно взять неизменившееся.
    previous: Option<Built>,
    /// Берутся ли удары физики, какие уже известны, вместо того чтобы дождаться всех.
    hurries: bool,
    /// Каким показать монтаж.
    look: FrameLook,
}

impl<'plan> Materials<'plan> {
    fn new(
        plan: &'plan PlaybackPlan,
        offline: &HashSet<MediaId>,
        automation: &'plan SoundAutomation,
        shelves: &'plan Shelves,
        permits: &'plan EffectPermits,
    ) -> Self {
        let files: HashMap<MediaId, SourceFile> = plan
            .sources()
            .iter()
            .filter(|source| !offline.contains(&source.resolved().media()))
            .filter_map(|source| {
                let path = source.resolved().asset_path()?;
                let file = SourceFile {
                    path: PathBuf::from(path.as_str()),
                    color: source.resolved().color(),
                    sides: source
                        .resolved()
                        .frame_size()
                        .map(|frame| [frame.width(), frame.height()].map(f64::from)),
                    is_still: source.is_still(),
                    content: source.content_key().revision().value(),
                };
                Some((source.resolved().media(), file))
            })
            .collect();
        let mut contents: BTreeMap<PathBuf, u64> = BTreeMap::new();
        for file in files.values() {
            // Один файл бывает у двух источников. Номера только растут, и переписали его — вырастет и больший.
            let own = contents.entry(file.path.clone()).or_default();
            *own = file.content.max(*own);
        }
        Self {
            plan,
            automation,
            shelves,
            permits,
            files,
            contents: FileContents::of(contents),
            montages: RefCell::default(),
            dressed: RefCell::default(),
            previous: None,
            hurries: false,
            look: FrameLook::Finished,
        }
    }

    fn studio(&self) -> Studio<'_> {
        Studio {
            graphs: &self.shelves.sounds,
            format: self.audio_format(),
        }
    }

    fn audio_format(&self) -> AudioFormat {
        AudioFormat {
            sample_rate: self.plan.settings().audio().sample_rate_hz(),
            channels: sound_channels(self.plan.settings()),
        }
    }

    /// Содержимое составного клипа. Клип не бывает вложен сам в себя — это держит документ,
    /// поэтому спуск всегда заканчивается.
    fn montage(&self, compound: CompoundId) -> Option<Arc<Timeline>> {
        if let Some(ready) = self.montages.borrow().get(&compound) {
            return Some(ready.clone());
        }
        let montage = self.plan.compound(compound)?;
        let built = self
            .unchanged(compound, montage)
            .unwrap_or_else(|| Arc::new(self.nested_timeline(montage)));
        self.montages.borrow_mut().insert(compound, built.clone());
        Some(built)
    }

    /// Вложенный монтаж живёт в своём кадре, в каком бы формате ни показали главный.
    fn nested_timeline(&self, montage: &MontagePlan) -> Timeline {
        let usual = self.plan.settings().material_frame();
        let frame = montage.frame().unwrap_or(usual);
        montage_timeline(self.plan, montage, frame, frame, self)
    }

    /// Составной клип из прошлой сборки, если ни он, ни вложенное в него не изменилось.
    fn unchanged(&self, compound: CompoundId, montage: &MontagePlan) -> Option<Arc<Timeline>> {
        let previous = self.previous.as_ref()?;
        let same = previous
            .plan
            .compound(compound)?
            .has_same_playback_as(montage)
            && self.keeps_insides_of(montage, previous);
        same.then(|| previous.montages.get(&compound).cloned())?
    }

    /// Прежними ли остались звук монтажа и всё, что в него вложено.
    fn keeps_insides_of(&self, montage: &MontagePlan, previous: &Built) -> bool {
        previous.automation.sounds_same_in(self.automation, montage)
            && montage.compounds().iter().all(|inner| {
                let before = previous.montages.get(inner);
                let now = self.montage(*inner);
                before
                    .zip(now)
                    .is_some_and(|(before, now)| Arc::ptr_eq(before, &now))
            })
    }

    /// Собственное содержимое копии графики.
    fn dressed(&self, clip: &PlaybackClip, montage: &MontagePlan) -> Arc<Timeline> {
        let known = |shelf: &DressedMontages| {
            let mut copies = shelf.get(&clip.id())?.iter();
            let found = copies.find(|(known, _)| clip.is_dressed_like(known));
            found.map(|(_, ready)| ready.clone())
        };
        if let Some(ready) = known(&self.dressed.borrow()) {
            return ready;
        }
        let previous = self.previous.as_ref();
        let previous = previous.filter(|previous| self.keeps_insides_of(montage, previous));
        let built = previous
            .and_then(|previous| known(&previous.dressed))
            .unwrap_or_else(|| Arc::new(self.nested_timeline(montage)));
        let mut shelf = self.dressed.borrow_mut();
        let copies = shelf.entry(clip.id()).or_default();
        copies.push((clip.clone(), built.clone()));
        built
    }

    /// Материал клипа. `None` — у клипа его нет или файл недоступен.
    fn material(&self, clip: &PlaybackClip) -> Option<Material> {
        match clip.content() {
            ClipContent::Media(media) => {
                let file = self.files.get(media)?;
                Some(Material::File(file.path.clone()))
            }
            ClipContent::Compound(compound) => match clip.dressed() {
                Some(own) => Some(Material::Montage(self.dressed(clip, own))),
                None => self.montage(*compound).map(Material::Montage),
            },
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Instrument(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force => None,
        }
    }

    /// Профиль, которым снят файл клипа.
    fn profile(&self, clip: &PlaybackClip) -> Option<color::Profile> {
        let ClipContent::Media(media) = clip.content() else {
            return None;
        };
        self.files.get(media)?.color.profile()
    }

    /// Очистка голоса клипа, если она включена.
    fn cleaning(&self, clip: &PlaybackClip, material: &Material) -> Option<VoiceCleaning> {
        let (Material::File(source), true) = (material, clip.voice_care().is_cleaned()) else {
            return None;
        };
        Some(VoiceCleaning {
            voice: VoiceFile {
                source: source.clone(),
                channels: sound_channels(self.plan.settings()),
                shelf: self.shelves.voices.clone(),
            },
            strength: clip.voice_care().cleaning() / 100.0,
        })
    }

    /// Что сделать с картинкой файла до монтажа.
    fn retouch(&self, clip: &PlaybackClip) -> Retouch {
        let noise = (clip.style().denoise > 0).then(|| NoiseCleaning {
            shelf: self.shelves.clean.clone(),
            percent: clip.style().denoise,
        });
        let care = clip.style().detail;
        let detail = care.is_on().then(|| {
            let look = DetailLook {
                size: match care.size {
                    DetailSize::Same => detail::DetailSize::Same,
                    DetailSize::Double => detail::DetailSize::Double,
                    DetailSize::Quadruple => detail::DetailSize::Quadruple,
                },
                quality: match care.quality {
                    DetailQuality::Fast => detail::DetailQuality::Fast,
                    DetailQuality::Best => detail::DetailQuality::Best,
                },
                clean: noise.as_ref().map(NoiseCleaning::mark),
                ..self.shelves.detail.look()
            };
            Detailing {
                shelf: self.shelves.detail.with_look(look),
                percent: care.strength,
            }
        });
        Retouch { noise, detail }
    }

    fn segment(&self, clip: &PlaybackClip) -> Option<MediaSegment> {
        // Назад клип начинается с конца своего материала; сам конец ему уже не принадлежит.
        let shown = |source: Time| match clip.motion() {
            ClipMotion::Reverse => to_media_time(source).saturating_sub(MediaTime::from_ticks(1)),
            ClipMotion::Forward | ClipMotion::Hold => to_media_time(source),
        };
        let rendering = clip.speed_rendering();
        Some(MediaSegment {
            material: self.material(clip)?,
            profile: self.profile(clip),
            retouch: Box::new(self.retouch(clip)),
            source_start: shown(clip.source_time_at(clip.timeline().start())),
            pace: pace(clip, shown),
            pitch: match rendering.pitch {
                SoundPitch::Keep => Pitch::Keep,
                SoundPitch::FollowSpeed => Pitch::FollowSpeed,
            },
            frames: match rendering.frames {
                speed_curve::FrameFill::Repeat => FrameFill::Repeat,
                speed_curve::FrameFill::Blend => FrameFill::Blend,
                speed_curve::FrameFill::Smooth => FrameFill::Smooth(self.shelves.smooth.clone()),
            },
            parts: match clip.content() {
                ClipContent::Compound(_) => parts_of(clip, self.plan.inside_of(clip)),
                _ => None,
            },
        })
    }
}

/// Ход клипа. Одна скорость остаётся точной дробью, кривая приходит готовыми отрезками.
fn pace(clip: &PlaybackClip, shown: impl Fn(Time) -> MediaTime) -> Pace {
    let steady = |numerator, denominator| {
        Pace::Steady(PlaybackSpeed {
            numerator,
            denominator,
        })
    };
    match (clip.motion(), clip.speed().constant()) {
        (ClipMotion::Hold, _) => steady(0, 1),
        (motion, Some(speed)) => {
            let forward = signed(speed.ratio().numerator());
            let numerator = if motion == ClipMotion::Reverse {
                -forward
            } else {
                forward
            };
            steady(numerator, signed(speed.ratio().denominator()))
        }
        (_, None) => Pace::Varying(
            clip.stretches()
                .into_iter()
                .map(|stretch| Stretch {
                    offset: to_media_time(stretch.offset),
                    source: shown(stretch.source),
                    speed: stretch.speed,
                })
                .collect(),
        ),
    }
}

/// Дроби скорости ограничены моделью (0,1–4), поэтому потолок здесь недостижим.
fn signed(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Переходы документа, разложенные по клипам, которые они соединяют.
struct Transitions<'plan> {
    all: &'plan [creative::Transition],
}

impl<'plan> Transitions<'plan> {
    fn new(montage: &'plan MontagePlan) -> Self {
        Self {
            all: montage.transitions(),
        }
    }

    /// Половины длительности склеек с переходом в начале и в конце звукового клипа.
    fn halves(&self, clip: ClipId) -> (MediaTime, MediaTime) {
        let half = |found: Option<&creative::Transition>| {
            found.map_or(MediaTime::ZERO, |transition| {
                MediaTime::from_ticks(transition.duration().ticks() / 2)
            })
        };
        (
            half(
                self.all
                    .iter()
                    .find(|item| item.joint().incoming() == Some(clip)),
            ),
            half(
                self.all
                    .iter()
                    .find(|item| item.joint().outgoing() == Some(clip)),
            ),
        )
    }
}

impl Materials<'_> {
    /// Файл, из которого маски клипа вырезают предметы. `None` — у титра, слоя и составного клипа его нет, а
    /// бывает, что он пропал.
    fn footage(&self, clip: &PlaybackClip) -> Option<Footage> {
        let ClipContent::Media(media) = clip.content() else {
            return None;
        };
        let file = self.files.get(media)?;
        Some(Footage {
            source: file.path.clone(),
            profile: file.color.profile(),
            recipe: self.shelves.recipe.clone(),
            shelf: self.shelves.cutouts.clone(),
        })
    }
}

/// Звуковой клип. Переход на звуковой дорожке — это наложение: оба клипа заходят
/// друг на друга на половину перехода, один затихает, другой нарастает.
fn audio_clip(
    height: usize,
    clip: &PlaybackClip,
    materials: &Materials<'_>,
    transitions: &Transitions<'_>,
    seams: &Seams,
) -> Option<AudioClip> {
    if clip.selected_stream().of_material() != Some(MediaKind::Audio) {
        return None;
    }
    // Недоступный файл молчит; о пропаже сообщает библиотека.
    let segment = materials.segment(clip)?;
    let mut range = to_media_range(clip.timeline());
    let (before, after) = transitions.halves(clip.id());
    // Раньше начала файла заглянуть нельзя: наложение укорачивается до запаса материала.
    // Перед началом клипа материала может не хватить; у обратного хода он с другого края,
    // и там движок сам отдаёт тишину.
    let before = segment
        .room_before()
        .map_or(before, |handle| before.min(handle));
    let segment = segment.started_earlier(before);
    range.start = range.start.saturating_sub(before);
    range.end = range.end.saturating_add(after);
    let path = sound_of(clip, materials);
    // Спад гасит весь звук вместе с хвостом, а без спада эхо доигрывает за концом клипа.
    let falls = after > MediaTime::ZERO || clip.fades().fade_out() > Time::ZERO;
    let tail = if falls { MediaTime::ZERO } else { path.tail };
    range.end = range.end.saturating_add(tail);
    Some(AudioClip {
        id: clip.id().value(),
        height,
        range,
        tail,
        cleaning: materials.cleaning(clip, &segment.material),
        segment,
        style: Arc::new(ClipVoice {
            look: ClipLook(clip.clone()),
            levelling: materials.automation.levelling(clip.id()),
        }),
        effects: path.effects,
        // На склейке с переходом громкостью управляет он.
        fade_in: fade_length(before, clip.fades().fade_in()).max(seams.before(clip.id())),
        fade_out: fade_length(after, clip.fades().fade_out()).max(seams.after(clip.id())),
    })
}

/// Склейки, где из материала что-то вырезано. Волна по их сторонам не сходится, и без короткого
/// спада на месте вырезанного слова слышен щелчок. Простой разрез не тронут: звук за ним
/// продолжается отсчёт в отсчёт.
struct Seams {
    outgoing: HashSet<ClipId>,
    incoming: HashSet<ClipId>,
}

impl Seams {
    /// Уху хватает, чтобы не слышать щелчка, и мало, чтобы услышать провал громкости.
    const FADE: Time = Time::from_ticks(TICKS_PER_SECOND / 250);

    fn of(montage: &MontagePlan) -> Self {
        let pairs = montage.audio().tracks().iter();
        let pairs = pairs.flat_map(|track| track.clips().windows(2));
        let cut = pairs.filter(|pair| {
            let missing = pair[0].cut_before(&pair[1]);
            missing.is_some_and(|missing| missing > Time::ZERO)
        });
        let (outgoing, incoming) = cut.map(|pair| (pair[0].id(), pair[1].id())).unzip();
        Self { outgoing, incoming }
    }

    fn before(&self, clip: ClipId) -> MediaTime {
        Self::fade(self.incoming.contains(&clip))
    }

    fn after(&self, clip: ClipId) -> MediaTime {
        Self::fade(self.outgoing.contains(&clip))
    }

    fn fade(is_cut: bool) -> MediaTime {
        if is_cut {
            to_media_time(Self::FADE)
        } else {
            MediaTime::ZERO
        }
    }
}

/// Перевод одного эффекта на язык движка.
pub(super) type Translate<E> = Arc<dyn Fn(&EffectInstance, &Moment<'_>) -> Option<E> + Send + Sync>;

/// Путь звука клипа через его эффекты.
fn sound_of(clip: &PlaybackClip, materials: &Materials<'_>) -> SoundPath {
    let piece = Piece {
        within: clip.timeline(),
        effects: clip.effects(),
    };
    let with_nodes = has_nodes(clip.effects());
    let with_nodes = with_nodes.then(|| sound_path(None, &[piece], &[clip], materials.studio()));
    with_nodes.flatten().unwrap_or_else(|| SoundPath {
        effects: clip_effects(
            clip,
            // Звуку вырезать нечего.
            None,
            Arc::new(|effect: &EffectInstance, at: &Moment<'_>| {
                effects::audio_effect(effect, at.local)
            }),
        ),
        tail: MediaTime::ZERO,
    })
}

/// Включённые эффекты клипа, которые понимает `translate`.
pub(super) fn clip_effects<E: SideBySide + Debug + Clone + 'static>(
    clip: &PlaybackClip,
    footage: Option<Footage>,
    translate: Translate<E>,
) -> Effects<E> {
    let start = Moment::start_of(clip, footage.as_ref());
    let is_animated = clip.effects().instances().iter().any(|effect| {
        let animated = effect.changes_over_time() || effect.masks().changes_over_time();
        // Рябь и всё, у чего есть свой расчёт, меняются всегда, пусть ручки и стоят.
        effect.enabled()
            && (effect.ripples().is_some()
                || effect.remembers()
                || (animated || clip.changes_from_outside()) && translate(effect, &start).is_some())
    });
    let at_start = (!is_animated).then(|| translated(clip, &translate, &start));
    at_start.map_or_else(
        || {
            Effects::Animated(Arc::new(ClipEffects {
                clip: clip.clone(),
                footage: footage.clone(),
                translate: translate.clone(),
            }))
        },
        Effects::Constant,
    )
}

/// Эффекты клипа, ручки которых меняются со временем. Кривые считает модель.
struct ClipEffects<E> {
    clip: PlaybackClip,
    footage: Option<Footage>,
    translate: Translate<E>,
}

impl<E> Debug for ClipEffects<E> {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("ClipEffects").field(&self.clip).finish()
    }
}

fn translated<E: SideBySide>(
    clip: &PlaybackClip,
    translate: &Translate<E>,
    moment: &Moment<'_>,
) -> Vec<E> {
    working_effects(clip.effects(), |effect| translate(effect, moment))
}

impl<E: SideBySide> EffectSource<E> for ClipEffects<E> {
    fn effects_at(&self, at: media_engine::timeline::Moment<'_>) -> Vec<E> {
        let clip = self.clip.worn_at(at);
        let moment = Moment::new(&clip, to_project_time(at.at), self.footage.as_ref());
        translated(&clip, &self.translate, &moment)
    }
}

/// Слой на звуковой дорожке: меняет звук всех дорожек под ней.
fn audio_layer(
    height: usize,
    clip: &PlaybackClip,
    materials: &Materials<'_>,
) -> Option<AudioLayer> {
    if clip.selected_stream() != SelectedStream::Adjustment(MediaKind::Audio) {
        return None;
    }
    Some(AudioLayer {
        id: clip.id().value(),
        height,
        range: to_media_range(clip.timeline()),
        style: Arc::new(ClipLook(clip.clone())),
        effects: sound_of(clip, materials).effects,
        fade_in: to_media_time(clip.fades().fade_in()),
        fade_out: to_media_time(clip.fades().fade_out()),
    })
}

/// Переход занимает по половине длины с каждой стороны склейки.
fn fade_length(transition_half: MediaTime, own: Time) -> MediaTime {
    if transition_half > MediaTime::ZERO {
        transition_half.saturating_add(transition_half)
    } else {
        to_media_time(own)
    }
}

/// Отвечает движку, как клип выглядит в нужный момент. Ключевые кадры считает модель.
#[derive(Debug)]
struct ClipLook(PlaybackClip);

/// Вид частиц, которые остаются в кадре, когда клип едет: едет только место, откуда они летят.
#[derive(Debug)]
struct TrailLook(PlaybackClip);

impl StyleSource for TrailLook {
    fn visual_at(&self, at: media_engine::timeline::Moment<'_>) -> VisualStyle {
        motion::look_at(&self.0.worn_at(at), at.at).unmoved()
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        1.0
    }
}

impl StyleSource for ClipLook {
    fn visual_at(&self, at: media_engine::timeline::Moment<'_>) -> VisualStyle {
        motion::look_at(&self.0.worn_at(at), at.at)
    }

    fn gain_at(&self, at: MediaTime) -> f32 {
        (self.0.evaluated_style_at(to_project_time(at)).volume / 100.0).max(0.0)
    }
}

/// Громкость клипа вместе с выравниванием голоса.
#[derive(Debug)]
struct ClipVoice {
    look: ClipLook,
    /// Во времени от начала клипа.
    levelling: GainCurve,
}

impl StyleSource for ClipVoice {
    fn visual_at(&self, at: media_engine::timeline::Moment<'_>) -> VisualStyle {
        self.look.visual_at(at)
    }

    fn gain_at(&self, at: MediaTime) -> f32 {
        let start = to_media_time(self.look.0.timeline().start());
        self.look.gain_at(at) * self.levelling.gain_at(at.saturating_sub(start))
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
