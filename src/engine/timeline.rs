//! Перевод снимка документа в таймлайн движка: единицы, порядок слоёв, эффекты, переходы.
use super::plan::{
    MontagePlan, PlaybackPlan, PlaybackTrack,
    track::{PlaybackClip, SelectedStream},
};
use super::shelves::Shelves;
use super::{
    automation::SoundAutomation,
    cutouts::Footage,
    effect_permits::EffectPermits,
    effects,
    frame_look::FrameLook,
    masks::{self, Moment},
    titles,
};
use crate::model::detail::{DetailQuality, DetailSize};
use crate::model::source_color::SourceColor;
use crate::model::{
    creative::{self, EffectInstance, EffectStack, StackPart},
    ids::{ClipId, CompoundId, MediaId},
    media::MediaKind,
    project::{ClipContent, ClipMotion},
    settings::AudioSettings,
    speed_curve::{self, SoundPitch},
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use media_engine::timeline::AudioEffect;
use media_engine::timeline::{Veil, VeilFrame, VeilSight};
use media_engine::{
    denoise::NoiseCleaning,
    detail::{self, DetailLook, Detailing},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::*,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt::{Debug, Formatter},
    path::PathBuf,
    sync::Arc,
};

/// Движок сводит моно и стерео. Старый проект мог попросить больше — получит стерео.
const MOST_CHANNELS: u16 = 2;

/// Тики документа и движка совпадают, поэтому перевод точный.
pub(crate) const fn to_media_time(at: Time) -> MediaTime {
    MediaTime::from_ticks(at.ticks())
}

pub(crate) const fn to_project_time(at: MediaTime) -> Time {
    Time::from_ticks(at.ticks())
}

fn to_media_range(range: TimeRange) -> MediaRange {
    MediaRange::new(to_media_time(range.start()), to_media_time(range.end()))
}

/// Собирает таймлайн движка. `offline` — материалы, чьих файлов сейчас нет на месте.
pub(crate) fn build_timeline(
    plan: &PlaybackPlan,
    offline: &HashSet<MediaId>,
    automation: &SoundAutomation,
    shelves: &Shelves,
    permits: &EffectPermits,
) -> Timeline {
    let materials = Materials::new(plan, offline, automation, shelves, permits);
    open_timeline(plan, &materials)
}

/// Собирает таймлайны один за другим, пока монтаж правят. Составной клип, который не изменился,
/// отдаётся тем же объектом: движок продолжает его звук и картинку с того же места.
#[derive(Default)]
pub(crate) struct TimelineBuilder {
    previous: Option<Built>,
}

/// Файл материала и то, чем его проявлять.
#[derive(Clone, PartialEq)]
struct SourceFile {
    path: PathBuf,
    color: SourceColor,
}

/// Прошлая сборка.
struct Built {
    plan: Arc<PlaybackPlan>,
    files: HashMap<MediaId, SourceFile>,
    automation: Arc<SoundAutomation>,
    /// Проверенный эффект обязан появиться и внутри составного клипа.
    permits: EffectPermits,
    montages: HashMap<CompoundId, Arc<Timeline>>,
}

impl TimelineBuilder {
    /// Другой вид монтажа, который только что собран. Вид меняет эффекты самих клипов, поэтому
    /// содержимое составных клипов берётся готовым.
    pub(crate) fn build_look(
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
        materials.look = look;
        Some(open_timeline(&built.plan, &materials))
    }

    pub(crate) fn build(
        &mut self,
        plan: &Arc<PlaybackPlan>,
        offline: &HashSet<MediaId>,
        automation: &Arc<SoundAutomation>,
        shelves: &Shelves,
        permits: &EffectPermits,
    ) -> Timeline {
        let mut materials = Materials::new(plan, offline, automation, shelves, permits);
        materials.previous = self.previous.take().filter(|previous| {
            previous.permits == *permits && previous.suits(plan, &materials.files)
        });
        let timeline = open_timeline(plan, &materials);
        self.previous = Some(Built {
            plan: plan.clone(),
            files: materials.files,
            automation: automation.clone(),
            permits: permits.clone(),
            montages: materials.montages.into_inner(),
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
                settings.frame_size(),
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
        ..montage_timeline(plan, plan.montage(), materials)
    }
}

/// Один монтаж: открытый или вложенный. Кадр, частота и звук у них общие — проектные.
fn montage_timeline(
    plan: &PlaybackPlan,
    montage: &MontagePlan,
    materials: &Materials<'_>,
) -> Timeline {
    let settings = plan.settings();
    let rate = settings.frame_rate().ratio();
    let transitions = Transitions::new(montage);
    let seams = Seams::of(montage);
    Timeline {
        canvas: PixelSize {
            width: settings.frame_size().width(),
            height: settings.frame_size().height(),
        },
        frame_rate: FrameRate {
            numerator: u32::try_from(rate.numerator()).unwrap_or(u32::MAX),
            denominator: u32::try_from(rate.denominator()).unwrap_or(u32::MAX),
        },
        audio: AudioFormat {
            sample_rate: settings.audio().sample_rate_hz(),
            channels: sound_channels(plan),
        },
        duration: to_media_time(montage.duration()),
        // В документе верхняя дорожка первая, движок рисует снизу вверх.
        visual_tracks: montage
            .visual()
            .tracks()
            .iter()
            .rev()
            .filter(|track| track.contributes_to_output())
            .map(|track| visual_track(track, materials, &transitions))
            .collect(),
        audio_tracks: audio_tracks(montage, materials.automation).collect(),
        master: MasterOutput::default(),
        // Клипы молчащей дорожки остаются: выключить звук посреди волны без щелчка движок может,
        // только пока дорожка у него есть. Читать её файлы он при этом не станет.
        audio_clips: sounding_clips(montage, |_| true)
            // У стоп-кадра звука нет: время в нём стоит.
            .filter(|(_, clip)| clip.motion() != ClipMotion::Hold)
            .filter_map(|(height, clip)| audio_clip(height, clip, materials, &transitions, &seams))
            .collect(),
        audio_layers: sounding_clips(montage, PlaybackTrack::contributes_to_output)
            .filter_map(|(height, clip)| audio_layer(height, clip))
            .collect(),
    }
}

/// Сколько каналов сводит движок.
fn sound_channels(plan: &PlaybackPlan) -> u16 {
    plan.settings().audio().channels().min(MOST_CHANNELS)
}

/// Звуковые дорожки и их высота, считая снизу.
fn tracks_from_below(montage: &MontagePlan) -> impl Iterator<Item = (usize, &PlaybackTrack)> {
    montage.audio().tracks().iter().rev().enumerate()
}

fn audio_tracks(
    montage: &MontagePlan,
    automation: &SoundAutomation,
) -> impl Iterator<Item = AudioTrack> {
    tracks_from_below(montage).map(|(height, track)| AudioTrack {
        id: track.id().value(),
        height,
        gain: if track.clips_are_heard() {
            track.mix().volume.gain()
        } else {
            0.0
        },
        balance: Balance::new(f32::from(track.mix().balance.percent()) / 100.0),
        effects: track_effects(track),
        automation: automation.ducking(track.id()),
    })
}

/// Ручки эффектов дорожки во времени не меняются.
fn track_effects(track: &PlaybackTrack) -> Effects<AudioEffect> {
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
    automation: &'plan SoundAutomation,
    /// Где лежит посчитанное впрок.
    shelves: &'plan Shelves,
    /// Какие эффекты проверены.
    permits: &'plan EffectPermits,
    /// Каждый составной клип собирается один раз, сколько бы копий его ни показывало.
    montages: RefCell<HashMap<CompoundId, Arc<Timeline>>>,
    /// Прошлая сборка, из которой можно взять неизменившееся.
    previous: Option<Built>,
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
        Self {
            plan,
            automation,
            shelves,
            permits,
            files: plan
                .sources()
                .iter()
                .filter(|source| !offline.contains(&source.resolved().media()))
                .filter_map(|source| {
                    let path = source.resolved().asset_path()?;
                    let file = SourceFile {
                        path: PathBuf::from(path.as_str()),
                        color: source.resolved().color(),
                    };
                    Some((source.resolved().media(), file))
                })
                .collect(),
            montages: RefCell::default(),
            previous: None,
            look: FrameLook::Finished,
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
            .unwrap_or_else(|| Arc::new(montage_timeline(self.plan, montage, self)));
        self.montages.borrow_mut().insert(compound, built.clone());
        Some(built)
    }

    /// Составной клип из прошлой сборки, если ни он, ни вложенное в него не изменилось.
    fn unchanged(&self, compound: CompoundId, montage: &MontagePlan) -> Option<Arc<Timeline>> {
        let previous = self.previous.as_ref()?;
        let same = previous
            .plan
            .compound(compound)?
            .has_same_playback_as(montage)
            && previous.automation.sounds_same_in(self.automation, montage)
            && montage.compounds().iter().all(|inner| {
                let before = previous.montages.get(inner);
                let now = self.montage(*inner);
                before
                    .zip(now)
                    .is_some_and(|(before, now)| Arc::ptr_eq(before, &now))
            });
        same.then(|| previous.montages.get(&compound).cloned())?
    }

    /// Материал клипа. `None` — у клипа его нет или файл недоступен.
    fn material(&self, clip: &PlaybackClip) -> Option<Material> {
        match clip.content() {
            ClipContent::Media(media) => {
                let file = self.files.get(media)?;
                Some(Material::File(file.path.clone()))
            }
            ClipContent::Compound(compound) => self.montage(*compound).map(Material::Montage),
            ClipContent::Text { .. } | ClipContent::Adjustment => None,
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
                channels: sound_channels(self.plan),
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

fn visual_track(
    track: &PlaybackTrack,
    materials: &Materials<'_>,
    transitions: &Transitions<'_>,
) -> VisualTrack {
    VisualTrack {
        clips: track
            .clips()
            .iter()
            .filter(|clip| clip.enabled())
            .filter_map(|clip| visual_clip(clip, materials))
            .collect(),
        transitions: transitions
            .all
            .iter()
            .filter_map(|transition| {
                // Без одной из сторон соединять нечего: остаётся обычная склейка.
                let shown = |id| {
                    track
                        .clips()
                        .iter()
                        .find(|clip| clip.id() == id && clip.enabled())
                };
                let length = MediaTime::from_ticks(transition.duration().ticks());
                let half = MediaTime::from_ticks(length.ticks() / 2);
                let (sides, range) = match transition.joint() {
                    creative::Joint::Cut { outgoing, incoming } => {
                        shown(incoming)?;
                        let cut = to_media_time(shown(outgoing)?.timeline().end());
                        let sides = Sides::Both {
                            outgoing: outgoing.value(),
                            incoming: incoming.value(),
                        };
                        (sides, [cut.saturating_sub(half), cut.saturating_add(half)])
                    }
                    creative::Joint::Entrance(clip) => {
                        let start = to_media_time(shown(clip)?.timeline().start());
                        let sides = Sides::Entrance(clip.value());
                        (sides, [start, start.saturating_add(length)])
                    }
                    creative::Joint::Exit(clip) => {
                        let end = to_media_time(shown(clip)?.timeline().end());
                        let sides = Sides::Exit(clip.value());
                        (sides, [end.saturating_sub(length), end])
                    }
                };
                // Отсутствующий или ещё не проверенный переход хранится в проекте, но здесь его
                // нет: видны сами клипы.
                let (settings, cost) = effects::transition(transition.kind(), materials.permits)?;
                Some(Transition {
                    sides,
                    range: MediaRange::new(range[0], range[1]),
                    settings,
                    cost,
                })
            })
            .collect(),
    }
}

fn visual_clip(clip: &PlaybackClip, materials: &Materials<'_>) -> Option<VisualClip> {
    let content = match clip.content() {
        ClipContent::Text { text } => {
            VisualContent::Text(Box::new(titles::text_content(text, clip)))
        }
        ClipContent::Adjustment => VisualContent::Adjustment,
        ClipContent::Media(_) | ClipContent::Compound(_) => {
            // Звуковой поток на видимой дорожке картинки не даёт.
            if clip.selected_stream().of_material() != Some(MediaKind::Video) {
                return None;
            }
            materials
                .segment(clip)
                .map_or(VisualContent::Missing, VisualContent::Media)
        }
    };
    let footage = materials.footage(clip);
    Some(VisualClip {
        id: clip.id().value(),
        range: to_media_range(clip.timeline()),
        content,
        style: Arc::new(ClipLook(clip.clone())),
        effects: materials
            .look
            .effects(clip, footage.clone(), materials.permits),
        masks: masks::clip_masks(clip, footage),
        veil: veil_of(clip, materials),
        steady: clip
            .steady_order()
            .and_then(|order| materials.shelves.steadied.get(&order).cloned()),
        blend: masks::blend_mode(clip.style().blend),
    })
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

/// Что проходит перед поверхностью, на которой клип лежит. Файл с ней мог пропасть: тогда закрывать
/// клипу нечем.
fn veil_of(clip: &PlaybackClip, materials: &Materials<'_>) -> Option<Arc<Veil>> {
    let watched = clip.surface_to_watch()?;
    let file = materials.files.get(&watched.source)?;
    let frames = watched.frames.iter().map(|frame| VeilFrame {
        from: to_media_time(frame.from),
        surface: frame.corners.into(),
        is_sure: frame.is_sure,
    });
    Some(Arc::new(Veil {
        source: file.path.clone(),
        profile: file.color.profile(),
        frames: frames.collect(),
        shelf: materials.shelves.veils.clone(),
    }))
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
    Some(AudioClip {
        id: clip.id().value(),
        height,
        range,
        cleaning: materials.cleaning(clip, &segment.material),
        segment,
        style: Arc::new(ClipVoice {
            look: ClipLook(clip.clone()),
            levelling: materials.automation.levelling(clip.id()),
        }),
        effects: sound_effects(clip),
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

fn sound_effects(clip: &PlaybackClip) -> Effects<AudioEffect> {
    clip_effects(
        clip,
        // Звуку вырезать нечего.
        None,
        Arc::new(|effect: &EffectInstance, at: &Moment<'_>| {
            effects::audio_effect(effect, at.local)
        }),
    )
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
        animated && effect.enabled() && translate(effect, &start).is_some()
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
    fn effects_at(&self, at: MediaTime) -> Vec<E> {
        let moment = Moment::new(&self.clip, to_project_time(at), self.footage.as_ref());
        translated(&self.clip, &self.translate, &moment)
    }
}

/// Слой на звуковой дорожке: меняет звук всех дорожек под ней.
fn audio_layer(height: usize, clip: &PlaybackClip) -> Option<AudioLayer> {
    if clip.selected_stream() != SelectedStream::Adjustment(MediaKind::Audio) {
        return None;
    }
    Some(AudioLayer {
        id: clip.id().value(),
        height,
        range: to_media_range(clip.timeline()),
        style: Arc::new(ClipLook(clip.clone())),
        effects: sound_effects(clip),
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

impl ClipLook {
    /// Нарастание картинки. Звук ту же длину получает отдельно: громкость растёт по синусу.
    fn fade_at(&self, at: MediaTime) -> f32 {
        let timeline = self.0.timeline();
        let inside = to_project_time(at).ticks() - timeline.start().ticks();
        self.0
            .fades()
            .level_at(Time::from_ticks(inside), timeline.duration())
    }
}

impl StyleSource for ClipLook {
    fn visual_at(&self, at: MediaTime) -> VisualStyle {
        let shown_at = to_project_time(at);
        let style = self.0.shown_style_at(shown_at);
        let (crop, middle) = (style.crop(), style.middle());
        VisualStyle {
            scale_x: f64::from(style.scale_x()) / 100.0,
            scale_y: f64::from(style.scale_y()) / 100.0,
            offset_x: f64::from(middle.x),
            offset_y: f64::from(middle.y),
            rotation_degrees: f64::from(style.rotation),
            opacity: f64::from(style.opacity) / 100.0 * f64::from(self.fade_at(at)),
            crop: Crop {
                left: f64::from(crop.left()),
                top: f64::from(crop.top()),
                right: f64::from(crop.right()),
                bottom: f64::from(crop.bottom()),
            },
            laid: self.0.laid_at(shown_at),
            veil: self.0.watched_at(shown_at).map(|sight| VeilSight {
                moment: to_media_time(sight.moment),
                on_frame: sight.corners.into(),
                hides: sight.goes_behind,
                settles: sight.matches_footage,
            }),
        }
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
    fn visual_at(&self, at: MediaTime) -> VisualStyle {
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
