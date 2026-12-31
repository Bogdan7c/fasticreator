//! Инструменты монтажа: клипы, звук которых создаёт граф.
//!
//! Подряд стоящие клипы одного инструмента играет один граф. Поэтому нота, которую держат через границу клипов, тянется без
//! второго удара, а хвост одного клипа звучит под следующим. Порознь играют клипы с разными обработками и те, у края
//! которых звук затухает или переходит в другой: спад гасит всё, вместе с хвостом.
use super::{
    AudioClip, ClipLook, ClipVoice, Material, Materials, MontagePlan, PlaybackTrack, Transitions,
    fade_length,
    falls::OneWorld,
    knocks,
    sound_path::{
        Piece, Player, StageKind, Studio, longest_tail, shape_of, sound_path, sound_time,
    },
    to_media_range, to_media_time, to_project_time, tracks_from_below,
};
use crate::{
    model::{
        creative::EffectStack,
        ids::{ClipId, NoteId, PatternId},
        instrument::Instrument,
        performance::Performance,
        project::ClipMotion,
        sound_nodes::{self, Wakes},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    plan::{
        track::PlaybackClip,
        tune::{Tune, TunedHits, TunedPattern},
    },
    sound_graphs::{SoundChoices, key_at},
};
use media_engine::{
    time::{MediaRange, MediaTime},
    timeline::{
        Echo, FrameFill, MediaSegment, Moment, Pace, Pitch, PlaybackSpeed, Reckoning, Retouch,
        Ringing, StyleSource, VisualStyle,
    },
};
use property::Id;
use sound::{Course, Node, Note, Point, Score, Strike};
use std::{collections::HashMap, sync::Arc};

/// Клип с инструментом, который здесь умеют играть.
struct Performer<'a> {
    clip: &'a PlaybackClip,
    performance: &'a Performance,
    tune: &'a Tune,
    node: &'static Node,
    shape: Vec<StageKind>,
    /// Половины склеек с переходом по краям клипа.
    halves: (MediaTime, MediaTime),
}

/// Клипы, которые играет один граф, по порядку.
struct Company<'a>(Vec<Performer<'a>>);

/// Звук всех инструментов монтажа.
pub(super) fn instruments(
    montage: &MontagePlan,
    materials: &Materials<'_>,
    transitions: &Transitions<'_>,
) -> Vec<AudioClip> {
    let tracks = tracks_from_below(montage);
    let companies = tracks.flat_map(|(height, track)| {
        let companies =
            companies_of(track, materials.studio().longest_tail(), transitions).into_iter();
        companies.map(move |company| (height, company))
    });
    companies
        .filter_map(|(height, company)| company.sound(height, montage, materials))
        .collect()
}

/// Инструменты, которые отвечают на удары, даже если ни одного удара ещё нет.
pub(super) fn echoes(
    montage: &MontagePlan,
    materials: &Materials<'_>,
    transitions: &Transitions<'_>,
    world: &OneWorld,
) -> Vec<Echo> {
    let mut echoes = Vec::new();
    for (height, track) in tracks_from_below(montage) {
        for company in companies_of(track, materials.studio().longest_tail(), transitions) {
            for own in &company.0 {
                let Tune::Hits(hits) = own.tune else {
                    continue;
                };
                let struck = knocks::struck(montage, hits.of()).find_map(PlaybackClip::bodies);
                echoes.extend(
                    world
                        .of(struck)
                        .map(|reckoning| company.echo(own, hits, (height, reckoning), materials)),
                );
            }
        }
    }
    echoes
}

/// Звук одного клипа на его месте монтажа: без обработок, громкости и соседей. Так его слушают уши и рисует таймлайн.
/// `None` — играть нечего. Удары приходят с монтажом, поэтому ответ на них здесь не слышен.
pub(super) fn alone(clip: &PlaybackClip, studio: Studio<'_>) -> Option<AudioClip> {
    let company = Company(vec![Performer::of(clip, &Transitions { all: &[] })?]);
    let performer = company.0.first()?;
    let player = company.player(performer.node, &MontagePlan::default(), false)?;
    let untouched = EffectStack::default();
    let piece = Piece {
        within: clip.timeline(),
        effects: &untouched,
    };
    let path = sound_path(Some(player), &[piece], &[clip], studio)?;
    let range = to_media_range(clip.timeline());
    Some(AudioClip {
        id: clip.id().value(),
        height: 0,
        range,
        tail: MediaTime::ZERO,
        segment: silence_from(range.start),
        cleaning: None,
        style: Arc::new(AsMade),
        effects: path.effects,
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
    })
}

/// Звук такой, каким его создал инструмент.
#[derive(Debug)]
struct AsMade;

impl StyleSource for AsMade {
    fn visual_at(&self, _: Moment<'_>) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        1.0
    }
}

/// Клипы, чьи удары слышат инструменты этого монтажа.
pub(super) fn listened(montage: &MontagePlan) -> impl Iterator<Item = ClipId> + '_ {
    let clips = montage.clips().filter(|clip| clip.enabled());
    clips
        .flat_map(|clip| match clip.tune() {
            Some(Tune::Hits(hits)) => hits.of(),
            _ => &[],
        })
        .copied()
}

/// Чей граф играет этот инструмент: подряд стоящие клипы одного инструмента играет граф первого из них. `None` — играть клипу нечем или
/// он выключен.
pub(crate) fn player_of(
    montage: &MontagePlan,
    clip: ClipId,
    choices: &SoundChoices,
) -> Option<ClipId> {
    let transitions = Transitions::new(montage);
    let has = |company: &Company<'_>| company.0.iter().any(|own| own.clip.id() == clip);
    let companies = tracks_from_below(montage)
        .flat_map(|(_, track)| companies_of(track, longest_tail(choices), &transitions));
    let own = companies.into_iter().find(has)?;
    own.0.first().map(|first| first.clip.id())
}

fn companies_of<'a>(
    track: &'a PlaybackTrack,
    longest_tail: MediaTime,
    transitions: &Transitions<'_>,
) -> Vec<Company<'a>> {
    let mut companies: Vec<Company<'a>> = Vec::new();
    let clips = track.clips().iter();
    // У стоп-кадра звука нет: время в нём стоит.
    let clips = clips.filter(|clip| clip.enabled() && clip.motion() != ClipMotion::Hold);
    for performer in clips.filter_map(|clip| Performer::of(clip, transitions)) {
        let mut known = companies.iter_mut().rev();
        match known.find(|company| company.welcomes(&performer, longest_tail)) {
            Some(company) => company.0.push(performer),
            None => companies.push(Company(vec![performer])),
        }
    }
    companies
}

impl<'a> Performer<'a> {
    /// `None` — клип не инструмент или играть за него здесь некому.
    fn of(clip: &'a PlaybackClip, transitions: &Transitions<'_>) -> Option<Self> {
        let performance = clip.performance()?;
        let instrument: &Instrument = performance.found()?;
        Some(Self {
            clip,
            performance,
            tune: clip.tune()?,
            node: instrument.node()?,
            shape: shape_of(clip.effects()),
            halves: transitions.halves(clip.id()),
        })
    }

    fn within(&self) -> TimeRange {
        self.clip.timeline()
    }

    fn piece(&self) -> Piece<'_> {
        Piece {
            within: self.within(),
            effects: self.clip.effects(),
        }
    }

    /// Когда клип слышно вместе с половинами переходов.
    fn heard(&self) -> MediaRange {
        let within = to_media_range(self.within());
        let (before, after) = self.halves;
        MediaRange::new(
            within.start.saturating_sub(before),
            within.end.saturating_add(after),
        )
    }

    /// Нарастает ли звук в начале клипа: прежнему хвосту под ним не звучать.
    fn rises(&self) -> bool {
        self.halves.0 > MediaTime::ZERO || self.clip.fades().fade_in() > Time::ZERO
    }

    /// Гаснет ли звук к концу клипа вместе с хвостом.
    fn falls(&self) -> bool {
        self.halves.1 > MediaTime::ZERO || self.clip.fades().fade_out() > Time::ZERO
    }
}

impl Company<'_> {
    /// Сыграет ли тот же граф и этот клип. Дальше самого долгого хвоста вспоминать нечего.
    fn welcomes(&self, next: &Performer<'_>, longest_tail: MediaTime) -> bool {
        let Some(last) = self.0.last() else {
            return false;
        };
        let gap = next.within().start().ticks() - last.within().end().ticks();
        last.performance.instrument() == next.performance.instrument()
            && last.shape == next.shape
            && !last.falls()
            && !next.rises()
            && (0..=longest_tail.ticks()).contains(&gap)
    }

    /// `None` — играть нечего.
    fn sound(
        &self,
        height: usize,
        montage: &MontagePlan,
        materials: &Materials<'_>,
    ) -> Option<AudioClip> {
        let (first, last) = (self.0.first()?, self.0.last()?);
        let pieces: Vec<Piece<'_>> = self.0.iter().map(Performer::piece).collect();
        let clips: Vec<&PlaybackClip> = self.0.iter().map(|own| own.clip).collect();
        let player = self.player(first.node, montage, materials.hurries)?;
        let path = sound_path(Some(player), &pieces, &clips, materials.studio())?;
        let (start, end) = (first.heard().start, last.heard().end);
        let tail = if last.falls() {
            MediaTime::ZERO
        } else {
            path.tail
        };
        let voices = self.0.iter().map(|own| {
            let voice = ClipVoice {
                look: ClipLook(own.clip.clone()),
                levelling: materials.automation.levelling(own.clip.id()),
            };
            (to_media_time(own.within().start()), voice)
        });
        Some(AudioClip {
            id: first.clip.id().value(),
            height,
            range: MediaRange::new(start, end.saturating_add(tail)),
            tail,
            segment: silence_from(start),
            cleaning: None,
            style: Arc::new(CompanyVoice(voices.collect())),
            effects: path.effects,
            fade_in: fade_length(first.halves.0, first.clip.fades().fade_in()),
            fade_out: fade_length(last.halves.1, last.clip.fades().fade_out()),
        })
    }

    /// Что слышно от ударов, на которые отвечает клип `own`.
    fn echo(
        &self,
        own: &Performer<'_>,
        hits: &TunedHits,
        (height, reckoning): (usize, Arc<dyn Reckoning>),
        materials: &Materials<'_>,
    ) -> Echo {
        let within = own.within();
        let studio = materials.studio();
        // Сколько тянется хвост, знает только собранный звук, поэтому играют один пробный удар.
        let mut played = Played::on(own.node);
        played.respond((0, within.start()), 1.0, hits);
        // Барабану на удар ноты не нужно: он звенит, пока звенит.
        let held = (!played.notes.is_empty()).then(|| hits.clone());
        let pieces: Vec<Piece<'_>> = self.0.iter().map(Performer::piece).collect();
        let clips: Vec<&PlaybackClip> = self.0.iter().map(|own| own.clip).collect();
        let player = played.score().map(|score| Player {
            nodes: vec![own.node],
            score,
            performances: self.0.iter().map(|own| own.performance).collect(),
        });
        let path = player.and_then(|own| sound_path(Some(own), &pieces, &clips, studio));
        let tail = path.map_or(studio.longest_tail(), |path| path.tail);
        let last = held.as_ref().map(|hits| hits.let_go_after(within.end()));
        let last = last.map_or(within.end(), |let_go| let_go.max(within.end()));
        let silent = to_media_time(last).saturating_add(tail);
        // Спад у конца гасит всё вместе с хвостом.
        let falls = self.0.last().filter(|last| last.falls());
        let end = falls.map_or(MediaTime::MAX, |last| last.heard().end);
        let heard = own.heard();
        Echo {
            height,
            reckoning,
            strikes: to_media_range(within),
            rings: Arc::new(Answered { held, tail }),
            heard: MediaRange::new(heard.start, heard.end.max(silent).min(end)),
        }
    }

    /// Инструмент со всем, что ему играть.
    fn player(
        &self,
        node: &'static Node,
        montage: &MontagePlan,
        hurries: bool,
    ) -> Option<Player<'_>> {
        let performances = self.0.iter().map(|own| own.performance).collect();
        if sound_nodes::wakes(node) == Wakes::Itself {
            let gate = gate()?;
            let within = self.0.iter().map(Performer::heard);
            let score = Score::default().with_curve(key_at(1), gate.1, open_within(within));
            return Some(Player {
                nodes: vec![node, gate.0],
                score,
                performances,
            });
        }
        let mut played = Played::on(node);
        for own in &self.0 {
            match own.tune {
                Tune::Notes(pattern) => played.play(own.clip.id(), pattern),
                Tune::Hits(hits) => played.answer(own.clip, hits, montage, hurries),
            }
        }
        Some(Player {
            nodes: vec![node],
            score: played.score()?,
            performances,
        })
    }
}

/// Звук, который читать неоткуда. Место в нём совпадает с местом на монтаже: клип, которому добавили соседа слева, звучит
/// дальше без перехода.
fn silence_from(start: MediaTime) -> MediaSegment {
    MediaSegment {
        material: Material::Silence,
        profile: None,
        retouch: Box::new(Retouch::default()),
        source_start: start,
        pace: Pace::Steady(PlaybackSpeed {
            numerator: 1,
            denominator: 1,
        }),
        pitch: Pitch::Keep,
        frames: FrameFill::Repeat,
        parts: None,
    }
}

/// Громкость клипов, которые играют вместе: у каждого своя, а за концом последнего — его.
#[derive(Debug)]
struct CompanyVoice(Vec<(MediaTime, ClipVoice)>);

impl StyleSource for CompanyVoice {
    fn visual_at(&self, _: Moment<'_>) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, at: MediaTime) -> f32 {
        let started = self.0.partition_point(|(start, _)| *start <= at);
        let voice = self.0.get(started.saturating_sub(1));
        voice.map_or(0.0, |(_, voice)| voice.gain_at(at))
    }
}

/// Узел-задвижка и его ручка. Ветер звучит сам и без неё дул бы и за краями клипа; стоит она до обработок, поэтому
/// эхо ветра доигрывает.
fn gate() -> Option<(&'static Node, Id)> {
    let node = sound::built_in_node(Id::new("gain")?)?;
    Some((node, node.knobs().first()?.id()))
}

/// Столько задвижка открывается и закрывается. Уху хватает, чтобы не слышать щелчка.
const GATE: i64 = TICKS_PER_SECOND / 250;

/// Кривая задвижки: открыта внутри клипов. Клипы, стоящие вплотную, её не закрывают.
fn open_within(clips: impl Iterator<Item = MediaRange>) -> Vec<Point> {
    let mut stretches: Vec<(i64, i64)> = Vec::new();
    for clip in clips {
        let (start, end) = (clip.start.ticks(), clip.end.ticks());
        match stretches.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => stretches.push((start, end)),
        }
    }
    let point = |at, value, course| Point {
        at: sound_time(Time::from_ticks(at)),
        value,
        course,
    };
    let points = stretches.into_iter().flat_map(|(start, end)| {
        let edge = GATE.min((end - start) / 2);
        [
            point(start, 0.0, Course::Line),
            point(start + edge, 100.0, Course::Step),
            point(end - edge, 100.0, Course::Line),
            point(end, 0.0, Course::Step),
        ]
    });
    points.collect()
}

/// Что инструмент сыграет в клипах, стоящих друг за другом.
struct Played {
    node: &'static Node,
    notes: Vec<Note>,
    strikes: Vec<Strike>,
    /// Ноты, которые в своём клипе не отпустили: круг, номер в списке.
    held: HashMap<(NoteId, i64), usize>,
    /// Первый клип каждого места, где лежит паттерн. Половины разрезанного клипа зовут ноты одинаково, поэтому разрез не
    /// меняет и того, что в звуке случайно.
    named_by: HashMap<(PatternId, Time), ClipId>,
}

impl Played {
    fn on(node: &'static Node) -> Self {
        Self {
            node,
            notes: Vec::new(),
            strikes: Vec::new(),
            held: HashMap::new(),
            named_by: HashMap::new(),
        }
    }

    fn play(&mut self, clip: ClipId, tuned: &TunedPattern) {
        let place = (tuned.pattern, tuned.begins);
        let clip = *self.named_by.entry(place).or_insert(clip);
        // Ноты прошлого клипа ждут только следующего: дальше они уже другие.
        let held = std::mem::take(&mut self.held);
        for tuned in &tuned.notes {
            let own = &tuned.played;
            let name = (own.note, own.round);
            let (at, let_go) = (own.timeline.start(), own.timeline.end());
            let (at, let_go) = (sound_time(at), sound_time(let_go));
            let mut place = self.notes.len();
            let continued = held.get(&name).copied();
            let continued = continued.filter(|place| self.notes[*place].let_go == at);
            if let (true, Some(before)) = (own.is_held_over, continued) {
                self.notes[before].let_go = let_go;
                place = before;
            } else if own.is_held_over && !sound_nodes::holds_notes(self.node) {
                // Удар был раньше клипа, и второй раз по колоколу не бьют.
                continue;
            } else {
                let id = sound::NoteId {
                    note: own.note.value(),
                    place: place_of(clip, own.round),
                };
                let mut note = Note::new(id, at, let_go, sound::Pitch(tuned.pitch))
                    .with_strength(tuned.strength);
                note.expression = tuned
                    .expression
                    .iter()
                    .map(|(id, value)| (*id, value.clone()))
                    .collect();
                self.notes.push(note);
            }
            if own.goes_on {
                self.held.insert(name, place);
            }
        }
    }

    /// Отвечает на удары, которые случились, пока клип идёт.
    fn answer(
        &mut self,
        clip: &PlaybackClip,
        hits: &TunedHits,
        montage: &MontagePlan,
        hurries: bool,
    ) {
        for struck in knocks::struck(montage, hits.of()) {
            let strikes = knocks::audible(struck, hurries);
            for (number, strike) in strikes.iter().enumerate() {
                if !clip.timeline().contains(strike.at) {
                    continue;
                }
                let id = knocks::id_of(struck.id().value(), number);
                self.respond((id, strike.at), strike.effect().min(1.0), hits);
            }
        }
    }

    /// Отвечает на один удар. `id` — номер, под которым его помнит звук.
    fn respond(&mut self, (id, strike): (u64, Time), strength: f32, hits: &TunedHits) {
        // Своей высоты удара у инструмента может и не быть, а человек вправе назвать другую.
        let pitch = hits.pitch();
        let pitch = if self.node.hits().is_none() {
            Some(pitch.unwrap_or(hits.tonic()))
        } else {
            pitch
        };
        let at = sound_time(strike);
        let Some(pitch) = pitch else {
            self.strikes.push(Strike { id, at, strength });
            return;
        };
        // Удар приходится на один клип: второго звучания у него нет.
        let id = sound::NoteId::once(id);
        let let_go = sound_time(hits.let_go_after(strike));
        let note = Note::new(id, at, let_go, sound::Pitch(pitch));
        self.notes.push(note.with_strength(strength));
    }

    /// `None` — ни одной ноты и ни одного удара.
    fn score(self) -> Option<Score> {
        let mut score = Score::default();
        let notes = Some(self.notes).filter(|notes| !notes.is_empty());
        let notes = notes.filter(|_| self.node.notes().is_some());
        let strikes = Some(self.strikes).filter(|strikes| !strikes.is_empty());
        if notes.is_none() && strikes.is_none() {
            return None;
        }
        if let Some(notes) = notes {
            score = score.plus_notes(key_at(0), notes);
        }
        if let Some(strikes) = strikes {
            score = score.with_strikes(key_at(0), strikes);
        }
        Some(score)
    }
}

/// Сколько слышен ответ инструмента на удар.
#[derive(Debug)]
struct Answered {
    /// Ноту держат столько, сколько велено. `None` — ноты нет.
    held: Option<TunedHits>,
    /// Хвост после неё.
    tail: MediaTime,
}

impl Ringing for Answered {
    fn earliest_heard_at(&self, at: MediaTime) -> MediaTime {
        let let_go = at.saturating_sub(self.tail);
        self.held.as_ref().map_or(let_go, |held| {
            to_media_time(held.held_since(to_project_time(let_go)))
        })
    }
}

/// Сколько бит места отдано номеру круга.
const ROUNDS: u32 = 20;

/// Место звучания: у каждого клипа и каждого круга своё. Кругов у клипа меньше, чем помещается в отведённые биты: столько
/// нот он не играет.
const fn place_of(clip: ClipId, round: i64) -> u64 {
    clip.value() << ROUNDS | (round as u64 & ((1 << ROUNDS) - 1))
}

/// Из какого клипа звучит нота и какой это круг паттерна в нём.
pub(crate) const fn origin_of(place: u64) -> (ClipId, u64) {
    let clip = ClipId::from_value(place >> ROUNDS);
    (clip, place & ((1 << ROUNDS) - 1))
}
