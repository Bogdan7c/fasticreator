//! Путь звука через эффекты: фильтры FFmpeg идут по одному, а узлы, стоящие подряд, едут одним графом.
//!
//! Ручки узлов граф ведёт сам по кривым в моментах монтажа. Поэтому граф собирают один раз на всё звучание, а не заново
//! на каждый кусок, и ключ срабатывает в свой отсчёт.
use super::{Moment, PlaybackClip, to_project_time};
use crate::{
    effects,
    model::{
        creative::{EffectInstance, EffectStack, StackPart},
        keyframe::KeyframeTrack,
        performance::Performance,
        sound_nodes,
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    sound_graphs::{SoundChoices, SoundGraphs, key_at},
};
use media_engine::{
    audio::TrackGraph,
    time::MediaTime,
    timeline::{AudioEffect, AudioFormat, EffectSource, Effects},
};
use property::{Id, Knob, KnobKind, KnobValue};
use sound::{Course, Node, NodeKey, Point, ProjectTime, Score};
use std::sync::Arc;

/// Шаг, с которым кривую ручки перекладывают в партитуру: между точками она идёт прямой. Чаще ухо разницы не слышит, а
/// точек становилось бы больше.
const SAMPLED: Time = Time::from_ticks(TICKS_PER_SECOND / 100);
/// За столько ручка переходит к значению следующего клипа. Скачок слышен щелчком, а к началу клипа значение уже его.
const JOINED: Time = Time::from_ticks(TICKS_PER_SECOND / 250);

/// Клип или дорожка на своём куске монтажа. Клипы, которые играет один граф, идут друг за другом.
#[derive(Clone, Copy)]
pub(super) struct Piece<'a> {
    pub(super) within: TimeRange,
    pub(super) effects: &'a EffectStack,
}

/// Где собирают графы и в каком формате они звучат.
#[derive(Clone, Copy)]
pub(super) struct Studio<'a> {
    pub(super) graphs: &'a SoundGraphs,
    pub(super) format: AudioFormat,
}

impl Studio<'_> {
    /// Дольше этого хвост не звучит.
    pub(super) fn longest_tail(self) -> MediaTime {
        longest_tail(self.graphs.choices())
    }
}

pub(super) fn longest_tail(choices: &SoundChoices) -> MediaTime {
    MediaTime::from_secs_f64(choices.longest_tail.as_secs_f64())
}

/// Чем начинается путь, если звук создают, а не читают.
pub(super) struct Player<'a> {
    pub(super) nodes: Vec<&'static Node>,
    /// Ноты, удары и всё, что решили за человека. Ручки первого узла сюда добавляются из `performances`.
    pub(super) score: Score,
    /// Каким инструментом играет каждый кусок.
    pub(super) performances: Vec<&'a Performance>,
}

/// Собранный путь.
pub(super) struct SoundPath {
    pub(super) effects: Effects<AudioEffect>,
    /// Сколько графы звучат после того, как звук на входе кончился.
    pub(super) tail: MediaTime,
}

/// Одна остановка пути.
enum Stage<'a> {
    Filter(&'a EffectInstance),
    /// Узлы, стоящие подряд.
    Nodes(Vec<(&'static Node, &'a EffectInstance)>),
}

/// Из каких остановок путь состоит. Клипы с одинаковым видом пути может играть один граф.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum StageKind {
    Filter(Id),
    Nodes(Vec<Id>),
}

fn node_of(effect: &EffectInstance) -> Option<&'static Node> {
    sound_nodes::node_of(effect.kind().settings()?.effect())
}

fn stages(effects: &EffectStack) -> Vec<Stage<'_>> {
    let mut stages: Vec<Stage<'_>> = Vec::new();
    let working = effects.working().into_iter();
    // Звук идёт только по очереди: другого порядка модель ему и не даёт.
    let working = working.flat_map(|part| match part {
        StackPart::Single(effect) => vec![effect],
        StackPart::SideBySide(together) => together,
    });
    for effect in working {
        match (node_of(effect), stages.last_mut()) {
            (Some(node), Some(Stage::Nodes(nodes))) => nodes.push((node, effect)),
            (Some(node), _) => stages.push(Stage::Nodes(vec![(node, effect)])),
            // Чужой и незнакомый эффекты звук не меняют; от момента это не зависит.
            (None, _) if effects::audio_effect(effect, Time::ZERO).is_some() => {
                stages.push(Stage::Filter(effect));
            }
            (None, _) => {}
        }
    }
    stages
}

pub(super) fn shape_of(effects: &EffectStack) -> Vec<StageKind> {
    let kinds = stages(effects).into_iter().map(|stage| match stage {
        Stage::Filter(effect) => effect.kind().catalog_id().map(StageKind::Filter),
        Stage::Nodes(nodes) => {
            let nodes = nodes.iter().map(|(node, _)| node.id());
            Some(StageKind::Nodes(nodes.collect()))
        }
    });
    kinds.flatten().collect()
}

/// Есть ли среди эффектов узлы. Без них звук идёт прежней дорогой, до бита.
pub(super) fn has_nodes(effects: &EffectStack) -> bool {
    let instances = effects.instances().iter();
    instances
        .filter(|effect| effect.enabled())
        .any(|effect| node_of(effect).is_some())
}

/// Чьи ручки у узла на одном куске.
#[derive(Clone, Copy)]
enum Knobs<'a> {
    Played(&'a Performance),
    Applied(&'a EffectInstance),
}

impl Knobs<'_> {
    /// Значение ручки в момент `at` от начала клипа.
    fn value_at(self, id: Id, at: Time) -> Option<KnobValue> {
        match self {
            Self::Played(performance) => performance.value_at(id, at),
            Self::Applied(effect) => effect.value_at(id, at),
        }
    }

    /// Моменты, в которые нужно спросить значение, чтобы не потерять ход ручки за время `length`.
    fn moments(self, id: Id, length: Time) -> Vec<Time> {
        let keyframes = match self {
            Self::Played(performance) => performance.keyframes(),
            Self::Applied(effect) => effect.keyframes(),
        };
        let track = keyframes.track(id);
        let is_led = keyframes.lead(id).is_some();
        if track.is_none() && !is_led {
            return vec![Time::ZERO];
        }
        // Ведомую ручку спрашивают всё время, а идущую по ключам — там, где её ход не прямой.
        let bends = track.into_iter().flat_map(KeyframeTrack::bends);
        let whole = is_led.then_some((Time::ZERO, None));
        let steps = bends.chain(whole).flat_map(|(from, to)| {
            let from = from.ticks().max(0);
            let to = to.map_or(length, |to| to.min(length)).ticks();
            (from / SAMPLED.ticks()..=to / SAMPLED.ticks()).map(|step| step * SAMPLED.ticks())
        });
        // Сами ключи спрашиваются отдельно: скачок обязан случиться в свой отсчёт.
        let keys = track.into_iter().flat_map(KeyframeTrack::keys);
        let mut moments: Vec<Time> = steps
            .map(Time::from_ticks)
            .chain(keys.map(|key| key.at))
            .filter(|at| *at >= Time::ZERO && *at <= length)
            .chain([Time::ZERO, length])
            .collect();
        moments.sort_unstable();
        moments.dedup();
        moments
    }
}

/// Значение ручки числом партитуры: выключатель — ноль или один, вариант списка — его номер. `None` — такого вида ручки у
/// узлов не бывает.
fn number_of(knob: &Knob, value: &KnobValue) -> Option<f32> {
    match (knob.kind(), value) {
        (KnobKind::Number(_), KnobValue::Number(number)) => Some(*number),
        (KnobKind::Flag { .. }, KnobValue::Flag(is_on)) => Some(f32::from(u8::from(*is_on))),
        (KnobKind::Choice(choice), KnobValue::Choice(id)) => {
            let place = choice.options().iter().position(|option| option.id == *id);
            place.map(|place| place as f32)
        }
        _ => None,
    }
}

pub(super) const fn sound_time(at: Time) -> ProjectTime {
    ProjectTime::from_ticks(at.ticks())
}

/// Кривая ручки через все куски. Соседние одинаковые точки сливаются.
fn curve(knob: &Knob, pieces: &[(TimeRange, Knobs<'_>)]) -> Vec<Point> {
    let mut points: Vec<Point> = Vec::new();
    for (within, knobs) in pieces {
        let start = within.start().ticks();
        let mut own = knobs.moments(knob.id(), within.duration()).into_iter();
        let mut own = own.by_ref().filter_map(|local| {
            let value = knobs.value_at(knob.id(), local)?;
            Some((start + local.ticks(), number_of(knob, &value)?))
        });
        if let Some((at, value)) = own.next() {
            lead_to(&mut points, at, value);
            push(&mut points, at, value);
        }
        own.for_each(|(at, value)| push(&mut points, at, value));
    }
    points
}

/// Подводит прежнее значение к первой точке следующего клипа.
fn lead_to(points: &mut Vec<Point>, at: i64, value: f32) {
    let Some(last) = points.last_mut() else {
        return;
    };
    let turns_at = at - JOINED.ticks();
    if last.value != value && turns_at > last.at.ticks() {
        let held = last.value;
        last.course = Course::Step;
        push(points, turns_at, held);
    }
}

fn push(points: &mut Vec<Point>, at: i64, value: f32) {
    let point = Point {
        at: ProjectTime::from_ticks(at),
        value,
        course: Course::Line,
    };
    if let [.., before, last] = &mut points[..]
        && before.value == value
        && last.value == value
        && before.course == last.course
    {
        last.at = point.at;
        return;
    }
    points.push(point);
}

fn with_knobs(
    mut score: Score,
    key: NodeKey,
    node: &Node,
    pieces: &[(TimeRange, Knobs<'_>)],
) -> Score {
    for knob in node.knobs() {
        let points = curve(knob, pieces);
        let first = points.first().map(|point| point.value);
        let Some(first) = first else {
            continue;
        };
        score = if points.iter().all(|point| point.value == first) {
            score.with_knob(key, knob.id(), first)
        } else {
            score.with_curve(key, knob.id(), points)
        };
    }
    score
}

/// Готовая остановка пути.
#[derive(Clone, Debug)]
enum Stop {
    Filter,
    Graph(TrackGraph),
}

/// Собирает путь. Все куски обязаны проходить его одинаково, см. [`shape_of`]. `None` — играть нечем: инструмент не
/// собрался, и причина уже названа.
pub(super) fn sound_path(
    player: Option<Player<'_>>,
    pieces: &[Piece<'_>],
    clips: &[&PlaybackClip],
    studio: Studio<'_>,
) -> Option<SoundPath> {
    let of_pieces: Vec<Vec<Stage<'_>>> = pieces.iter().map(|piece| stages(piece.effects)).collect();
    let first = of_pieces.first()?;
    let mut graphs: Vec<Draft<'_>> = Vec::new();
    let mut order: Vec<Option<usize>> = Vec::new();
    if let Some(player) = player {
        order.push(Some(graphs.len()));
        graphs.push(Draft::played(player, pieces));
    }
    for (place, stage) in first.iter().enumerate() {
        let Stage::Nodes(nodes) = stage else {
            order.push(None);
            continue;
        };
        // Узлы сразу за инструментом едут с ним одним графом.
        if !matches!(order.last(), Some(Some(_))) {
            order.push(Some(graphs.len()));
            graphs.push(Draft::default());
        }
        let Some(draft) = graphs.last_mut() else {
            continue;
        };
        for (index, (node, _)) in nodes.iter().enumerate() {
            let applied = pieces.iter().zip(&of_pieces).filter_map(|(piece, stages)| {
                let Stage::Nodes(nodes) = stages.get(place)? else {
                    return None;
                };
                Some((piece.within, Knobs::Applied(nodes.get(index)?.1)))
            });
            draft.add(node, applied.collect());
        }
    }
    let mut tail = MediaTime::ZERO;
    let mut ready = Vec::with_capacity(graphs.len());
    for draft in graphs {
        let is_played = draft.is_played;
        let graph = draft.finish(studio);
        if graph.is_none() && is_played {
            return None;
        }
        let own = graph
            .as_ref()
            .map_or(MediaTime::ZERO, |graph| tail_of(graph, studio));
        tail = tail.saturating_add(own);
        ready.push(graph);
    }
    let stops = order.into_iter().filter_map(|stop| match stop {
        None => Some(Stop::Filter),
        // Обработка, которая не собралась, пропускает звук как есть.
        Some(graph) => ready[graph].clone().map(Stop::Graph),
    });
    let source = PathEffects {
        stops: stops.collect(),
        clips: clips.iter().map(|clip| (*clip).clone()).collect(),
    };
    Some(SoundPath {
        effects: source.settled(first),
        tail,
    })
}

/// Чьи ручки у узла на каждом куске.
type Courses<'a> = Vec<(TimeRange, Knobs<'a>)>;

/// Граф, который ещё собирают.
#[derive(Default)]
struct Draft<'a> {
    nodes: Vec<&'static Node>,
    score: Score,
    knobs: Vec<(NodeKey, &'static Node, Courses<'a>)>,
    is_played: bool,
}

impl<'a> Draft<'a> {
    fn played(player: Player<'a>, pieces: &[Piece<'a>]) -> Self {
        let performances = player.performances.into_iter().map(Knobs::Played);
        let performances = pieces.iter().map(|piece| piece.within).zip(performances);
        let first = player.nodes.first();
        Self {
            knobs: first
                .map(|node| (key_at(0), *node, performances.collect()))
                .into_iter()
                .collect(),
            nodes: player.nodes,
            score: player.score,
            is_played: true,
        }
    }

    fn add(&mut self, node: &'static Node, pieces: Courses<'a>) {
        self.knobs.push((key_at(self.nodes.len()), node, pieces));
        self.nodes.push(node);
    }

    fn finish(self, studio: Studio<'_>) -> Option<TrackGraph> {
        let chain: Vec<Id> = self.nodes.iter().map(|node| node.id()).collect();
        let mut knobs = self.knobs.iter();
        let score = knobs.try_fold(self.score, |score, (key, node, pieces)| {
            Some(with_knobs(score, *key, node, pieces))
        })?;
        let prepared = studio.graphs.prepared(&chain);
        let graph = prepared.and_then(|graph| TrackGraph::new(graph, score));
        graph
            .inspect_err(|failure| eprintln!("Обработка звука не собрана: {failure}"))
            .ok()
    }
}

/// Сколько граф звучит после конца входа. Бесконечное эхо обрывает настройка.
fn tail_of(graph: &TrackGraph, studio: Studio<'_>) -> MediaTime {
    let longest = studio.longest_tail();
    // Граф, которому не подошёл формат звука, назовёт причину сам, когда дойдёт до игры.
    let frames = graph
        .timing(studio.format)
        .map_or(Some(0), |timing| timing.tail.frames());
    let frames = frames.and_then(|frames| i64::try_from(frames).ok());
    frames.map_or(longest, |frames| {
        MediaTime::from_samples(frames, studio.format.sample_rate).min(longest)
    })
}

/// Путь, фильтры которого идут за своими ключами. Графы за своими идут сами.
#[derive(Debug)]
struct PathEffects {
    stops: Vec<Stop>,
    /// Клипы по порядку. Пусто у дорожки: её ручки стоят.
    clips: Vec<PlaybackClip>,
}

impl PathEffects {
    /// `first` — остановки первого куска. Пока меняться нечему, список эффектов постоянный.
    fn settled(self, first: &[Stage<'_>]) -> Effects<AudioEffect> {
        let filters = first.iter().filter_map(|stage| match stage {
            Stage::Filter(effect) => Some(*effect),
            Stage::Nodes(_) => None,
        });
        let filters: Vec<&EffectInstance> = filters.collect();
        let is_still = self.clips.len() <= 1 && !filters.iter().any(|it| it.changes_over_time());
        if filters.is_empty() || is_still {
            return Effects::Constant(self.passed(&filters, Time::ZERO));
        }
        Effects::Animated(Arc::new(self))
    }

    fn passed(&self, filters: &[&EffectInstance], at: Time) -> Vec<AudioEffect> {
        let mut filters = filters.iter();
        let stops = self.stops.iter().filter_map(|stop| match stop {
            Stop::Graph(graph) => Some(AudioEffect::Graph(graph.clone())),
            Stop::Filter => effects::audio_effect(filters.next()?, at),
        });
        stops.collect()
    }
}

impl EffectSource<AudioEffect> for PathEffects {
    fn effects_at(&self, at: media_engine::timeline::Moment<'_>) -> Vec<AudioEffect> {
        let shown = to_project_time(at.at);
        let started = self
            .clips
            .partition_point(|clip| clip.timeline().start() <= shown);
        let Some(clip) = self.clips.get(started.saturating_sub(1)) else {
            return Vec::new();
        };
        let moment = Moment::new(clip, shown, None);
        let stages = stages(clip.effects());
        let filters = stages.iter().filter_map(|stage| match stage {
            Stage::Filter(effect) => Some(*effect),
            Stage::Nodes(_) => None,
        });
        self.passed(&filters.collect::<Vec<_>>(), moment.local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music_tests::{clip_named, opened};
    use crate::plan::PlaybackPlan;
    use serde_json::json;

    /// Значение кривой так, как его ведёт граф.
    fn course_at(points: &[Point], at: i64) -> f32 {
        let next = points.partition_point(|point| point.at.ticks() <= at);
        let Some(before) = next.checked_sub(1).map(|index| points[index]) else {
            return points[0].value;
        };
        match points.get(next) {
            Some(after) if before.course == Course::Line => {
                let passed = (at - before.at.ticks()) as f32;
                let length = (after.at.ticks() - before.at.ticks()) as f32;
                before.value + (after.value - before.value) * passed / length
            }
            _ => before.value,
        }
    }

    /// Партитура ведёт ручку туда же, куда документ: по прямой, по плавной кривой и скачком, — и прямую не дробит.
    #[test]
    fn the_score_leads_a_knob_the_way_the_document_does() {
        let key = |at: &str, value: f64| {
            json!({"op": "key.set", "input": {"clip": {"$created": "pad"},
                "knob": "instrument.brightness", "at": at, "value": value}})
        };
        let ease = |at: &str, easing: &str| {
            json!({"op": "key.set_easing", "input": {"clip": {"$created": "pad"},
                "knob": "instrument.brightness", "at": at, "easing": easing}})
        };
        let project = opened(json!([
            {"op": "instrument.place", "as": "pad", "input": {"new": {
                "name": "Подклад", "sound": {"name": "pad"}, "timeline": {"start": "1s", "end": "601s"}}}},
            key("2s", 10.0),
            key("300s", 90.0),
            key("302s", 20.0),
            key("303s", 70.0),
            ease("300s", "smooth_both"),
            ease("302s", "hold"),
        ]));
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let id = clip_named(&project, "Подклад");
        let clip = plan.montage().clips().find(|clip| clip.id() == id).unwrap();
        let performance = clip.performance().unwrap();
        let knob = performance
            .found()
            .unwrap()
            .knob(Id::new("brightness").unwrap());
        let knob = knob.unwrap();
        let within = clip.timeline();
        let points = curve(knob, &[(within, Knobs::Played(performance))]);
        assert!((200..320).contains(&points.len()), "точек {}", points.len());
        for step in 0..6_000 {
            let local = Time::from_ticks(step * TICKS_PER_SECOND / 10 + 1);
            let shown = performance.value_at(knob.id(), local).unwrap();
            let shown = shown.number().unwrap();
            let led = course_at(&points, within.start().ticks() + local.ticks());
            // Перед самым скачком кривая десять миллисекунд идёт к нему.
            let track = performance.keyframes().track(knob.id()).unwrap();
            let next = track.next(local).map(|key| key.at.ticks() - local.ticks());
            let is_jump = next.is_some_and(|left| left < SAMPLED.ticks());
            assert!(
                is_jump || (shown - led).abs() < 0.05,
                "{local:?}: {shown} и {led}"
            );
        }
    }

    /// Там, где клип сменяется другим, ручка уже стоит на его значении: нота первого же отсчёта звучит верно.
    #[test]
    fn a_knob_reaches_the_next_clip_in_time() {
        let mut points = Vec::new();
        push(&mut points, 0, 10.0);
        lead_to(&mut points, TICKS_PER_SECOND, 80.0);
        push(&mut points, TICKS_PER_SECOND, 80.0);
        assert_eq!(course_at(&points, TICKS_PER_SECOND), 80.0);
        assert_eq!(course_at(&points, TICKS_PER_SECOND / 2), 10.0);
        assert_eq!(course_at(&points, TICKS_PER_SECOND - JOINED.ticks()), 10.0);
    }
}
