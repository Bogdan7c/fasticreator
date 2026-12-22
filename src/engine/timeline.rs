//! Перевод снимка документа в таймлайн движка: единицы, порядок слоёв, эффекты, переходы.
use super::plan::{
    PlaybackPlan, PlaybackTrack,
    track::{PlaybackClip, SelectedStream},
};
use super::{effects, masks};
use crate::model::{
    creative::{self, EffectInstance, TextKind},
    ids::{ClipId, MediaId},
    media::MediaKind,
    project::{ClipContent, ClipMotion},
    time::{Time, TimeRange},
};
use media_engine::{
    time::{FrameRate, MediaRange, MediaTime},
    timeline::*,
};
use std::{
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
    let files = SourceFiles::new(plan, offline);
    let settings = plan.settings();
    let rate = settings.frame_rate().ratio();
    let transitions = Transitions::new(plan);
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
        duration: to_media_time(plan.duration()),
        // В документе верхняя дорожка первая, движок рисует снизу вверх.
        visual_tracks: plan
            .visual()
            .tracks()
            .iter()
            .rev()
            .filter(|track| track.contributes_to_output())
            .map(|track| visual_track(track, &files, &transitions))
            .collect(),
        audio_clips: sounding_clips(plan)
            // У стоп-кадра звука нет: время в нём стоит.
            .filter(|(_, clip)| clip.motion() != ClipMotion::Hold)
            .filter_map(|(height, clip)| audio_clip(height, clip, &files, &transitions))
            .collect(),
        audio_layers: sounding_clips(plan)
            .filter_map(|(height, clip)| audio_layer(height, clip))
            .collect(),
    }
}

/// Включённые клипы слышимых дорожек и высота их дорожки, считая снизу.
fn sounding_clips(plan: &PlaybackPlan) -> impl Iterator<Item = (usize, &PlaybackClip)> {
    plan.audio()
        .tracks()
        .iter()
        .rev()
        .enumerate()
        .filter(|(_, track)| track.contributes_to_output())
        .flat_map(|(height, track)| track.clips().iter().map(move |clip| (height, clip)))
        .filter(|(_, clip)| clip.enabled())
}

/// Где лежит файл каждого материала. Недоступные материалы сюда не попадают.
struct SourceFiles(HashMap<MediaId, PathBuf>);

impl SourceFiles {
    fn new(plan: &PlaybackPlan, offline: &HashSet<MediaId>) -> Self {
        Self(
            plan.sources()
                .iter()
                .filter(|source| !offline.contains(&source.resolved().media()))
                .filter_map(|source| {
                    let path = source.resolved().asset_path()?;
                    Some((source.resolved().media(), PathBuf::from(path.as_str())))
                })
                .collect(),
        )
    }

    fn segment(&self, media: MediaId, clip: &PlaybackClip) -> Option<MediaSegment> {
        let speed = clip.speed().ratio();
        let forward = signed(speed.numerator());
        let start = to_media_time(clip.source_time_at(clip.timeline().start()));
        let (numerator, source_start) = match clip.motion() {
            ClipMotion::Forward => (forward, start),
            // Клип начинается с конца своего материала; сам конец ему уже не принадлежит.
            ClipMotion::Reverse => (-forward, start.saturating_sub(MediaTime::from_ticks(1))),
            ClipMotion::Hold => (0, start),
        };
        Some(MediaSegment {
            path: self.0.get(&media)?.clone(),
            source_start,
            speed: PlaybackSpeed {
                numerator,
                denominator: signed(speed.denominator()),
            },
        })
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
    fn new(plan: &'plan PlaybackPlan) -> Self {
        Self {
            all: plan.transitions(),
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
    files: &SourceFiles,
    transitions: &Transitions<'_>,
) -> VisualTrack {
    VisualTrack {
        clips: track
            .clips()
            .iter()
            .filter(|clip| clip.enabled())
            .filter_map(|clip| visual_clip(clip, files))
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

fn visual_clip(clip: &PlaybackClip, files: &SourceFiles) -> Option<VisualClip> {
    let content = match clip.content() {
        ClipContent::Text { text } => text_content(text, clip),
        ClipContent::Adjustment => VisualContent::Adjustment,
        ClipContent::Media(media) => {
            // Звуковой поток на видимой дорожке картинки не даёт.
            if clip.selected_stream() != SelectedStream::Media(MediaKind::Video) {
                return None;
            }
            files
                .segment(*media, clip)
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
    files: &SourceFiles,
    transitions: &Transitions<'_>,
) -> Option<AudioClip> {
    let ClipContent::Media(media) = clip.content() else {
        return None;
    };
    if clip.selected_stream() != SelectedStream::Media(MediaKind::Audio) {
        return None;
    }
    // Недоступный файл молчит; о пропаже сообщает библиотека.
    let mut segment = files.segment(*media, clip)?;
    let mut range = to_media_range(clip.timeline());
    let (before, after) = transitions.halves(clip.id());
    // Раньше начала файла заглянуть нельзя: наложение укорачивается до запаса материала.
    // Перед началом клипа материала может не хватить; у обратного хода он с другого края,
    // и там движок сам отдаёт тишину.
    let before = if segment.speed.numerator > 0 {
        let handle = segment.source_start.as_secs_f64() / segment.speed.as_f64();
        before.min(MediaTime::from_secs_f64(handle))
    } else {
        before
    };
    segment.source_start = segment.source_time(MediaTime::ZERO.saturating_sub(before));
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
