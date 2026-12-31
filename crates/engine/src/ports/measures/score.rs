//! Чтения `sound.events` и `sound.route`: на каком отсчёте звучит каждый удар и каждая нота и каким путём звук идёт на самом деле.
//!
//! События берут из партитуры, по которой считают узлы, а путь — из прохода, который эти узлы считает. Описания графа, которое могло бы
//! от них отстать, здесь нет.
use super::{described as measured, empty_range, told};
use crate::{
    model::{
        ids::{ClipId, NoteId},
        project::{Clip, Place, Project},
    },
    ports::{
        input,
        montages::{Lacking, Need},
        sounds::{SoundCraft, need_of},
        workshop::Kit,
    },
    timeline::{knocks, music, to_media_time, to_project_time},
};
use kernel::{Frozen, ReadingAsked, reasons};
use media_engine::{
    audio::{GraphFailure, PassRole, PassRoute, SoundPlace, Store, TrackGraph},
    time::MediaTime,
    timeline::{AudioClip, AudioEffect, AudioFormat, Material, Moment as Instant, Timeline},
};
use operations::wire::{
    Around,
    ids::{ClipRef, Numbered as _},
    time::Moment,
};
use protocol::{Capability, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sound::{Event, EventKind, Lasting};
use std::{num::NonZeroU32, ops::Range, sync::atomic::AtomicBool};

pub(in crate::ports) const EVENTS: &str = "sound.events";
pub(in crate::ports) const ROUTE: &str = "sound.route";

/// Событий в ответе, если не сказано сколько, и больше скольких не бывает: дальше продолжают с `next_from`.
const USUAL_EVENTS: NonZeroU32 = NonZeroU32::new(200).unwrap();
const MOST_EVENTS: usize = 2_000;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EventsInput {
    /// Начало отрезка. Не названо — начало монтажа.
    #[serde(default)]
    from: Option<Moment>,
    /// Его конец, он в отрезок не входит. Не назван — конец монтажа вместе с хвостами.
    #[serde(default)]
    to: Option<Moment>,
    /// Только то, что играет этот клип или что издаёт падающий предмет этого клипа.
    #[serde(default)]
    clip: Option<ClipRef>,
    /// Сколько событий отдать, до 2000.
    #[serde(default = "usual_events")]
    most: NonZeroU32,
}

const fn usual_events() -> NonZeroU32 {
    USUAL_EVENTS
}

#[derive(Serialize, JsonSchema)]
struct EventsTold {
    /// Отсчётов в секунде: во всех номерах отсчётов здесь она одна, проектная, как в файле.
    rate: u32,
    /// Отрезок, о котором ответ: с этого отсчёта и до этого, не включая его.
    first_frame: i64,
    end_frame: i64,
    events: Vec<EventTold>,
    /// Отсчёт, с которого продолжить, если показано не всё.
    next_from: Option<i64>,
    /// Составные клипы со своим звуком: их события здесь не названы, у содержимого своё время.
    not_told: Vec<String>,
    /// Чего не хватило: «strikes» — физика не посчиталась, и её ударов в ответе нет.
    lacking: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct EventTold {
    /// Номер отсчёта от начала проекта, на котором событие начинается.
    frame: i64,
    /// Тот же миг временем монтажа, точно.
    at: String,
    /// Клип, чей граф его играет. У стука предмета это сам предмет.
    played_by: String,
    /// Сила; 1 — обычная.
    strength: f32,
    /// Отсчёт, с которого его уже не слышно. Пусто — сам он не кончается.
    until_frame: Option<i64>,
    #[serde(flatten)]
    what: WhatTold,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "what", rename_all = "snake_case")]
enum WhatTold {
    /// Нота паттерна.
    Note {
        note: String,
        /// Клип, в котором она лежит. Подряд стоящие клипы одного инструмента играет граф первого из них.
        clip: String,
        /// Какой это круг паттерна в клипе, с нуля.
        round: u64,
        /// Высота в полутонах MIDI: 69 — ля первой октавы.
        pitch: f32,
        /// Отсчёт, на котором ноту отпустили.
        let_go_frame: i64,
    },
    /// Удар предмета, на который отвечает инструмент: столкновение посчитала физика.
    Strike {
        /// Клип, который ударился.
        by: String,
        /// Какой это его удар по счёту, с нуля.
        number: u64,
        /// Высота ноты, которой инструмент ответил. Пусто — удар сыгран без высоты.
        pitch: Option<f32>,
    },
    /// Стук самого предмета: звук из файла, который на него положен.
    Knock { number: u64 },
}

/// Разобранная просьба о событиях.
pub(in crate::ports) struct EventsQuestion {
    need: Need,
    within: [Option<MediaTime>; 2],
    clip: Option<ClipId>,
    most: usize,
}

impl EventsQuestion {
    pub fn read(asked: &ReadingAsked<'_>) -> Result<Self, Refusal> {
        let input: EventsInput = input::read(asked.input)?;
        let frozen = &asked.frozen;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let moment = |moment: Option<Moment>, field| {
            let at = moment.map(|moment| input::field(moment, &around, field));
            Ok::<_, Refusal>(at.transpose()?.map(to_media_time))
        };
        let clip = input.clip.map(|clip| input::field(clip, &around, "clip"));
        let within = [moment(input.from, "from")?, moment(input.to, "to")?];
        if let [from, Some(to)] = within
            && to <= from.unwrap_or(MediaTime::ZERO)
        {
            return Err(empty_range());
        }
        Ok(Self {
            need: need_of(frozen, Place::MAIN),
            within,
            clip: clip.transpose()?,
            most: (input.most.get() as usize).min(MOST_EVENTS),
        })
    }

    pub fn answer(
        self,
        craft: &mut SoundCraft,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Value, Refusal> {
        let montage = craft.montage(self.need, kit, stop)?;
        let timeline = &montage.timeline;
        let format = timeline.audio;
        let sample = |at: MediaTime| at.to_samples(format.sample_rate);
        let [from, to] = self.within;
        let within = from.map_or(0, sample)..sample(to.unwrap_or(timeline.duration));
        let mut events: Vec<EventTold> = timeline
            .audio_clips
            .iter()
            .flat_map(|clip| events_of(clip, format, &within))
            .filter(|event| self.clip.is_none_or(|own| event.is_about(own)))
            .collect();
        events.sort_by_key(|event| event.frame);
        // Созвучие не рвут: продолжить с отсчёта, на котором оно началось, иначе было бы нельзя.
        let next_from = events.get(self.most).map(|event| event.frame);
        if let Some(next) = next_from {
            let whole = events.partition_point(|event| event.frame < next);
            // Больше событий на одном отсчёте, чем просили всего: отдают их вместе и идут дальше.
            let whole = if whole == 0 {
                events.partition_point(|event| event.frame <= next)
            } else {
                whole
            };
            events.truncate(whole);
        }
        let mut lacking = Lacking::default();
        let until = MediaTime::from_samples(within.end, format.sample_rate);
        lacking.note(
            montage.lacks_strikes(to_project_time(until)),
            Lacking::STRIKES,
        );
        if !lacking.is_empty() {
            craft.look_again(kit);
        }
        let shown_until = events.last().map(|event| event.frame);
        let next_from = next_from.map(|next| match shown_until {
            Some(last) if last >= next => last + 1,
            _ => next,
        });
        told(&EventsTold {
            rate: format.sample_rate,
            first_frame: within.start,
            end_frame: within.end,
            events,
            next_from,
            not_told: nested(timeline),
            lacking: lacking.names(),
        })
    }
}

impl EventTold {
    fn is_about(&self, clip: ClipId) -> bool {
        let name = clip.name();
        self.played_by == name
            || match &self.what {
                WhatTold::Note { clip, .. } => *clip == name,
                WhatTold::Strike { by, .. } => *by == name,
                WhatTold::Knock { .. } => false,
            }
    }
}

/// Составные клипы, внутри которых что-то звучит.
fn nested(timeline: &Timeline) -> Vec<String> {
    let clips = timeline.audio_clips.iter();
    clips
        .filter(|clip| matches!(clip.segment.material, Material::Montage(_)))
        .map(|clip| ClipId::from_value(clip.id).name())
        .collect()
}

fn events_of(clip: &AudioClip, format: AudioFormat, within: &Range<i64>) -> Vec<EventTold> {
    if let Some((owner, number)) = knocks::origin_of(clip.id) {
        let [frame, until] =
            [clip.range.start, clip.range.end].map(|at| at.to_samples(format.sample_rate));
        let knock = within.contains(&frame).then(|| EventTold {
            frame,
            at: moment_of(frame, format),
            played_by: owner.name(),
            strength: clip.style.gain_at(clip.range.start),
            until_frame: Some(until),
            what: WhatTold::Knock { number },
        });
        return knock.into_iter().collect();
    }
    let player = ClipId::from_value(clip.id).name();
    let mut events = Vec::new();
    for graph in graphs_of(clip) {
        // Клип звучит только на своём месте: за его краями партитуру никто не слышит.
        let [start, end] =
            [clip.range.start, clip.range.end].map(|at| at.to_samples(format.sample_rate));
        let within = within.start.max(start)..within.end.min(end);
        let own = graph.events(format, within).into_iter();
        events.extend(own.map(|event| event_told(event, &player, format)));
    }
    events
}

/// Графы клипа: эффекты после инструмента едут с ним одним графом.
fn graphs_of(clip: &AudioClip) -> Vec<TrackGraph> {
    let effects = clip.effects.at(Instant::from(clip.range.start));
    let graphs = effects.iter().filter_map(|effect| match effect {
        AudioEffect::Graph(graph) => Some(graph.clone()),
        _ => None,
    });
    graphs.collect()
}

fn event_told(event: Event, player: &str, format: AudioFormat) -> EventTold {
    let strike = |id, pitch| {
        knocks::origin_of(id).map(|(by, number)| WhatTold::Strike {
            by: by.name(),
            number,
            pitch,
        })
    };
    let what = match event.kind {
        EventKind::Strike { id } => strike(id, None).unwrap_or(WhatTold::Knock { number: id }),
        EventKind::Note { id, pitch, let_go } => {
            strike(id.note, Some(pitch.0)).unwrap_or_else(|| {
                let (clip, round) = music::origin_of(id.place);
                WhatTold::Note {
                    note: NoteId::from_value(id.note).name(),
                    clip: clip.name(),
                    round,
                    pitch: pitch.0,
                    let_go_frame: let_go,
                }
            })
        }
    };
    EventTold {
        frame: event.frame,
        at: moment_of(event.frame, format),
        played_by: player.to_owned(),
        strength: event.strength,
        until_frame: event.until,
        what,
    }
}

fn moment_of(frame: i64, format: AudioFormat) -> String {
    let at = MediaTime::from_samples(frame, format.sample_rate);
    super::moment_of(at).0
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RouteInput {
    /// Клип с инструментом или со звуковыми эффектами.
    clip: ClipRef,
}

#[derive(Serialize, JsonSchema)]
struct RouteTold {
    clip: String,
    /// Клип, чей граф его играет: подряд стоящие клипы одного инструмента играет граф первого из них.
    played_by: String,
    rate: u32,
    channels: u16,
    /// Графы клипа по порядку. Пусто — звук клипа проходит без них.
    graphs: Vec<GraphTold>,
}

#[derive(Serialize, JsonSchema)]
struct GraphTold {
    counted_by: CountedBy,
    /// Узлы в порядке счёта.
    nodes: Vec<String>,
    /// Проходы видеокарты по порядку. Пусто, если считает процессор.
    passes: Vec<PassTold>,
    /// Сколько раз звук переходит границу между процессором и видеокартой.
    copies: CopiesTold,
    /// На сколько отсчётов граф отстаёт. На дорожке это уже вычтено.
    latency_frames: u32,
    /// Сколько звука перед местом пуска граф проходит вхолостую, чтобы звучать как после сплошной игры. Пусто — с самого начала.
    warm_up_frames: Option<u64>,
    /// Сколько он звучит после конца входа. Пусто — бесконечно: его оборвёт настройка.
    tail_frames: Option<u64>,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CountedBy {
    Card,
    Processor,
}

#[derive(Serialize, JsonSchema)]
struct CopiesTold {
    /// Проходы, которые читают то, что положил процессор.
    from_processor: usize,
    /// Проходы, ответ которых читает процессор.
    to_processor: usize,
    /// Перекладывания внутри видеокарты на краях графа. Между проходами, которые считают узлы, звук не копируют: следующий читает те же
    /// байты, что написал прежний.
    on_card: usize,
}

#[derive(Serialize, JsonSchema)]
struct PassTold {
    label: String,
    hears: Vec<PlaceTold>,
    tells: Vec<PlaceTold>,
    /// Память узлов между блоками: проход её и читает, и пишет.
    keeps: Vec<PlaceTold>,
}

#[derive(Serialize, JsonSchema)]
struct PlaceTold {
    store: StoreTold,
    /// Байты буфера: с этого и до этого, не включая его.
    from: u64,
    to: u64,
}

/// Буфер, в котором лежит звук.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum StoreTold {
    /// Память, куда процессор кладёт вход: шейдер читает её на месте.
    HostInput,
    /// Видеопамять: кольца и память узлов.
    VideoMemory,
    /// Память, куда шейдер пишет ответ, а процессор читает его на месте.
    HostOutput,
}

impl From<&SoundPlace> for PlaceTold {
    fn from(place: &SoundPlace) -> Self {
        Self {
            store: match place.store {
                Store::HostInput => StoreTold::HostInput,
                Store::VideoMemory => StoreTold::VideoMemory,
                Store::HostOutput => StoreTold::HostOutput,
            },
            from: place.bytes.start,
            to: place.bytes.end,
        }
    }
}

impl From<&PassRoute> for PassTold {
    fn from(pass: &PassRoute) -> Self {
        let places = |places: &[SoundPlace]| places.iter().map(PlaceTold::from).collect();
        Self {
            label: pass.label.clone(),
            hears: places(&pass.hears),
            tells: places(&pass.tells),
            keeps: places(&pass.keeps),
        }
    }
}

/// Разобранная просьба о пути.
pub(in crate::ports) struct RouteQuestion {
    need: Need,
    clip: ClipId,
}

impl RouteQuestion {
    pub fn read(asked: &ReadingAsked<'_>) -> Result<Self, Refusal> {
        let input: RouteInput = input::read(asked.input)?;
        let frozen: &Frozen = &asked.frozen;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        Ok(Self {
            clip: input::field(input.clip, &around, "clip")?,
            need: need_of(frozen, Place::MAIN),
        })
    }

    pub fn answer(
        self,
        craft: &mut SoundCraft,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Value, Refusal> {
        let together = up_to(&self.need.frozen.document, self.clip);
        let montage = craft.montage(self.need, kit, stop)?;
        let timeline = &montage.timeline;
        let format = timeline.audio;
        let own = player_of(timeline, &together).ok_or_else(|| {
            // Инструмент мог ждать ударов, которых не посчитали: тогда он не молчит, а не дождался.
            let mut lacking = Lacking::default();
            let until = to_project_time(timeline.duration);
            lacking.note(montage.lacks_strikes(until), Lacking::STRIKES);
            if !lacking.is_empty() {
                craft.look_again(kit);
                return lacking.refusal();
            }
            Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::SOUND_NOT_PLAYED)
                .in_field("clip")
        })?;
        let graphs = graphs_of(own).into_iter();
        let graphs = graphs.map(|graph| graph_told(&graph, format));
        told(&RouteTold {
            clip: self.clip.name(),
            played_by: ClipId::from_value(own.id).name(),
            rate: format.sample_rate,
            channels: format.channels,
            graphs: graphs
                .collect::<Result<_, _>>()
                .map_err(|failure: GraphFailure| {
                    eprintln!("Путь звука не назван: {failure}");
                    Refusal::new(RefusalCode::Failed)
                        .because(reasons::ENGINE_FAILED)
                        .with("why", "sound")
                })?,
        })
    }
}

/// Клип и те, что стоят на его дорожке до него: ближайшие первыми.
fn up_to(document: &Project, clip: ClipId) -> Vec<(ClipId, MediaTime)> {
    let tracks = document.tracks().iter();
    let Some(track) = tracks.into_iter().find(|track| track.clip(clip).is_some()) else {
        return Vec::new();
    };
    let start = |clip: &Clip| to_media_time(clip.timeline().start());
    let own = track.clip(clip).map(start).unwrap_or_default();
    let mut clips: Vec<_> = track
        .clips()
        .iter()
        .map(|clip| (clip.id(), start(clip)))
        .collect();
    clips.retain(|(_, start)| *start <= own);
    clips.sort_by_key(|(_, start)| std::cmp::Reverse(*start));
    clips
}

/// Звук, который играет первый из этих клипов. `None` — сам он не звучит.
fn player_of<'a>(
    timeline: &'a Timeline,
    together: &[(ClipId, MediaTime)],
) -> Option<&'a AudioClip> {
    let (_, start) = together.first()?;
    let sounding = |id: ClipId| timeline.audio_clips.iter().find(|own| own.id == id.value());
    let own = together.iter().find_map(|(id, _)| sounding(*id))?;
    own.range.contains(*start).then_some(own)
}

fn graph_told(graph: &TrackGraph, format: AudioFormat) -> Result<GraphTold, GraphFailure> {
    let route = graph.route(format)?;
    let timing = graph.timing(format)?;
    let crossing = |places: fn(&PassRoute) -> &[SoundPlace], store| {
        let crosses = |pass: &&PassRoute| places(pass).iter().any(|place| place.store == store);
        route.iter().filter(crosses).count()
    };
    let frames = |lasting: Lasting| lasting.frames();
    Ok(GraphTold {
        counted_by: if route.is_empty() {
            CountedBy::Processor
        } else {
            CountedBy::Card
        },
        nodes: graph
            .graph()
            .graph()
            .nodes
            .iter()
            .map(|(_, node)| node.id().as_str().to_owned())
            .collect(),
        copies: CopiesTold {
            from_processor: crossing(|pass| &pass.hears, Store::HostInput),
            to_processor: crossing(|pass| &pass.tells, Store::HostOutput),
            on_card: route
                .iter()
                .filter(|pass| pass.role != PassRole::Counts)
                .count(),
        },
        passes: route.iter().map(PassTold::from).collect(),
        latency_frames: timing.latency,
        warm_up_frames: frames(timing.warm_up),
        tail_frames: frames(timing.tail),
    })
}

pub(super) fn described() -> [Capability; 2] {
    [
        measured::<EventsInput, EventsTold>(
            EVENTS,
            "События звука в отсчётах: каждая нота, каждый удар, на который отвечает инструмент, и каждый стук предмета. Берут их из \
             партитуры, по которой считает граф, поэтому номера отсчётов те же, что в файле.",
            Right::ReadSound,
            &[
                reasons::CARD_NOT_OPENED,
                operations::reasons::RANGE_EMPTY,
                reasons::ENGINE_FAILED,
            ],
        ),
        measured::<RouteInput, RouteTold>(
            ROUTE,
            "Каким путём звук клипа идёт на самом деле: проходы видеокарты по порядку, какие байты каких буферов каждый читает и пишет, \
             сколько раз звук переходит границу с процессором и на сколько граф отстаёт.",
            Right::ReadSound,
            &[
                reasons::CARD_NOT_OPENED,
                reasons::SOUND_NOT_PLAYED,
                reasons::RESOURCE_LACKING,
                reasons::ENGINE_FAILED,
            ],
        ),
    ]
}
