//! Перевод снимка документа в таймлайн движка: единицы, порядок слоёв, эффекты, переходы.
use super::plan::{
    MontagePlan, PlaybackPlan, PlaybackTrack,
    track::{PlaybackClip, SelectedStream},
};
use super::{effects, masks};
use crate::model::{
    creative::{self, EffectInstance, TextKind},
    ids::{ClipId, CompoundId, MediaId},
    media::MediaKind,
    project::{ClipContent, ClipMotion},
    speed_curve::{self, SoundPitch},
    time::{Time, TimeRange},
};
use media_engine::{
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

/// При каком значении ползунка экспозиции картинка становится вдвое ярче.
const EXPOSURE_PER_STOP: f64 = 50.0;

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
pub(crate) fn build_timeline(plan: &PlaybackPlan, offline: &HashSet<MediaId>) -> Timeline {
    let materials = Materials::new(plan, offline);
    montage_timeline(plan, plan.montage(), &materials)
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
            channels: settings.audio().channels(),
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
        audio_clips: sounding_clips(montage)
            // У стоп-кадра звука нет: время в нём стоит.
            .filter(|(_, clip)| clip.motion() != ClipMotion::Hold)
            .filter_map(|(height, clip)| audio_clip(height, clip, materials, &transitions))
            .collect(),
        audio_layers: sounding_clips(montage)
            .filter_map(|(height, clip)| audio_layer(height, clip))
            .collect(),
    }
}

/// Включённые клипы слышимых дорожек и высота их дорожки, считая снизу.
fn sounding_clips(montage: &MontagePlan) -> impl Iterator<Item = (usize, &PlaybackClip)> {
    montage
        .audio()
        .tracks()
        .iter()
        .rev()
        .enumerate()
        .filter(|(_, track)| track.contributes_to_output())
        .flat_map(|(height, track)| track.clips().iter().map(move |clip| (height, clip)))
        .filter(|(_, clip)| clip.enabled())
}

/// Из чего сделаны клипы: файлы и собранные составные клипы.
struct Materials<'plan> {
    plan: &'plan PlaybackPlan,
    /// Где лежит файл каждого материала. Недоступные материалы сюда не попадают.
    files: HashMap<MediaId, PathBuf>,
    /// Каждый составной клип собирается один раз, сколько бы копий его ни показывало.
    montages: RefCell<HashMap<CompoundId, Arc<Timeline>>>,
}

impl<'plan> Materials<'plan> {
    fn new(plan: &'plan PlaybackPlan, offline: &HashSet<MediaId>) -> Self {
        Self {
            plan,
            files: plan
                .sources()
                .iter()
                .filter(|source| !offline.contains(&source.resolved().media()))
                .filter_map(|source| {
                    let path = source.resolved().asset_path()?;
                    Some((source.resolved().media(), PathBuf::from(path.as_str())))
                })
                .collect(),
            montages: RefCell::default(),
        }
    }

    /// Содержимое составного клипа. Клип не бывает вложен сам в себя — это держит документ,
    /// поэтому спуск всегда заканчивается.
    fn montage(&self, compound: CompoundId) -> Option<Arc<Timeline>> {
        if let Some(ready) = self.montages.borrow().get(&compound) {
            return Some(ready.clone());
        }
        let montage = self.plan.compound(compound)?;
        let built = Arc::new(montage_timeline(self.plan, montage, self));
        self.montages.borrow_mut().insert(compound, built.clone());
        Some(built)
    }

    /// Материал клипа. `None` — у клипа его нет или файл недоступен.
    fn material(&self, clip: &PlaybackClip) -> Option<Material> {
        match clip.content() {
            ClipContent::Media(media) => self.files.get(media).cloned().map(Material::File),
            ClipContent::Compound(compound) => self.montage(*compound).map(Material::Montage),
            ClipContent::Text { .. } | ClipContent::Adjustment => None,
        }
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
            source_start: shown(clip.source_time_at(clip.timeline().start())),
            pace: pace(clip, shown),
            pitch: match rendering.pitch {
                SoundPitch::Keep => Pitch::Keep,
                SoundPitch::FollowSpeed => Pitch::FollowSpeed,
            },
            frames: match rendering.frames {
                speed_curve::FrameFill::Repeat => FrameFill::Repeat,
                speed_curve::FrameFill::Blend => FrameFill::Blend,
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

    /// Половины длительности переходов в начале и в конце клипа.
    fn halves(&self, clip: ClipId) -> (MediaTime, MediaTime) {
        let half = |found: Option<&creative::Transition>| {
            found.map_or(MediaTime::ZERO, |transition| {
                MediaTime::from_ticks(transition.duration().ticks() / 2)
            })
        };
        (
            half(self.all.iter().find(|item| item.incoming() == clip)),
            half(self.all.iter().find(|item| item.outgoing() == clip)),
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
                shown(transition.incoming())?;
                let outgoing = shown(transition.outgoing())?;
                visual_transition(transition, to_media_time(outgoing.timeline().end()))
            })
            .collect(),
    }
}

fn visual_transition(transition: &creative::Transition, cut: MediaTime) -> Option<Transition> {
    let kind = match transition.kind() {
        creative::TransitionKind::BuiltIn(kind) => effects::transition(*kind),
        // Чужой переход сохраняется в файле, но здесь остаётся обычной склейкой.
        creative::TransitionKind::Unknown { .. } => return None,
    };
    let half = MediaTime::from_ticks(transition.duration().ticks() / 2);
    Some(Transition {
        outgoing: transition.outgoing().value(),
        incoming: transition.incoming().value(),
        range: MediaRange::new(cut.saturating_sub(half), cut.saturating_add(half)),
        kind,
    })
}

fn visual_clip(clip: &PlaybackClip, materials: &Materials<'_>) -> Option<VisualClip> {
    let content = match clip.content() {
        ClipContent::Text { text } => text_content(text, clip),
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
    Some(VisualClip {
        id: clip.id().value(),
        range: to_media_range(clip.timeline()),
        content,
        style: Arc::new(ClipLook(clip.clone())),
        effects: clip_effects(clip, masks::masked_effect),
        masks: masks::clip_masks(clip),
        blend: masks::blend_mode(clip.style().blend),
    })
}

fn text_content(text: &str, clip: &PlaybackClip) -> VisualContent {
    let presentation = clip
        .text_presentation()
        .unwrap_or_else(creative::TextPresentation::title);
    let style = presentation.style();
    VisualContent::Text(TextContent {
        text: text.to_owned(),
        font_size: f64::from(style.font_size_points()),
        color: Rgba {
            red: style.color().red(),
            green: style.color().green(),
            blue: style.color().blue(),
            alpha: style.color().alpha(),
        },
        alignment: match style.alignment() {
            creative::TextAlignment::Left => TextAlignment::Left,
            creative::TextAlignment::Center => TextAlignment::Center,
            creative::TextAlignment::Right => TextAlignment::Right,
        },
        placement: match presentation.kind() {
            TextKind::Title => TextPlacement::Middle,
            TextKind::Subtitle { .. } => TextPlacement::Bottom,
        },
    })
}

/// Звуковой клип. Переход на звуковой дорожке — это наложение: оба клипа заходят
/// друг на друга на половину перехода, один затихает, другой нарастает.
fn audio_clip(
    height: usize,
    clip: &PlaybackClip,
    materials: &Materials<'_>,
    transitions: &Transitions<'_>,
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
        segment,
        style: Arc::new(ClipLook(clip.clone())),
        effects: clip_effects(clip, effects::audio_effect),
        // На склейке с переходом громкостью управляет он.
        fade_in: fade_length(before, clip.fades().fade_in()),
        fade_out: fade_length(after, clip.fades().fade_out()),
    })
}

/// Перевод одного эффекта на язык движка в момент от начала клипа.
type Translate<E> = fn(&EffectInstance, Time) -> Option<E>;

/// Включённые эффекты клипа, которые понимает `translate`.
fn clip_effects<E: Debug + Clone + 'static>(
    clip: &PlaybackClip,
    translate: Translate<E>,
) -> Effects<E> {
    let animated = ClipEffects {
        clip: clip.clone(),
        translate,
    };
    let mut enabled = animated.enabled();
    if enabled.any(|effect| {
        let animated = effect.keyframes().is_animated() || effect.masks().is_animated();
        animated && translate(effect, Time::ZERO).is_some()
    }) {
        drop(enabled);
        return Effects::Animated(Arc::new(animated));
    }
    drop(enabled);
    Effects::Constant(animated.at(Time::ZERO))
}

/// Эффекты клипа, ручки которых меняются со временем. Кривые считает модель.
struct ClipEffects<E> {
    clip: PlaybackClip,
    translate: Translate<E>,
}

impl<E> Debug for ClipEffects<E> {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("ClipEffects").field(&self.clip).finish()
    }
}

impl<E> ClipEffects<E> {
    fn enabled(&self) -> impl Iterator<Item = &EffectInstance> {
        let instances = self.clip.effects().instances().iter();
        instances.filter(|effect| effect.enabled())
    }

    fn at(&self, local: Time) -> Vec<E> {
        self.enabled()
            .filter_map(|effect| (self.translate)(effect, local))
            .collect()
    }
}

impl<E> EffectSource<E> for ClipEffects<E> {
    fn effects_at(&self, at: MediaTime) -> Vec<E> {
        self.at(self.clip.local_time(to_project_time(at)))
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
        effects: clip_effects(clip, effects::audio_effect),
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
        let style = self.0.evaluated_style_at(to_project_time(at));
        let crop = style.crop();
        VisualStyle {
            scale_x: f64::from(style.scale_x()) / 100.0,
            scale_y: f64::from(style.scale_y()) / 100.0,
            offset_x: f64::from(style.pos_x),
            offset_y: f64::from(style.pos_y),
            rotation_degrees: f64::from(style.rotation),
            opacity: f64::from(style.opacity) / 100.0 * f64::from(self.fade_at(at)),
            crop: Crop {
                left: f64::from(crop.left()),
                top: f64::from(crop.top()),
                right: f64::from(crop.right()),
                bottom: f64::from(crop.bottom()),
            },
            exposure_stops: f64::from(style.exposure) / EXPOSURE_PER_STOP,
            saturation: (1.0 + f64::from(style.saturation) / 100.0).max(0.0),
        }
    }

    fn gain_at(&self, at: MediaTime) -> f32 {
        (self.0.evaluated_style_at(to_project_time(at)).volume / 100.0).max(0.0)
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
