//! Что слышит движение клипа: звук монтажа, разложенный по времени этого монтажа.
//!
//! Клип помнит только просьбу: «бас с такой-то дорожки». Здесь проект находит для неё звук и отдаёт
//! его клипу после каждой правки и после каждого прослушанного файла. Дальше клип отвечает сам.
use super::{Clip, ClipContent, ClipMotion, Project, SequenceId, Track, TrackKind};
use crate::model::{
    ear::{Ear, EarSource, Levels, SoundKey},
    ids::{ClipId, InstrumentId, MotionId},
    keyframe::KeyframeParameter,
    knowledge::{Knowledge, Question, Seen},
    media::{MediaContentKey, MediaKind},
    time::{TICKS_PER_SECOND, Time, TimeSpan},
};
use property::Id;
use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, OnceLock},
};

/// Так часто отклик ищет самый сильный из недавних ударов.
const LOOK_BACK: Time = Time::from_ticks(TICKS_PER_SECOND / 100);

/// Звук одного монтажа, как он стоит на дорожках.
#[derive(Debug, Default)]
struct SoundMontage {
    pieces: Vec<SoundPiece>,
    known: KnownLevels,
}

essence::essence! {
    struct SoundMontage { pieces }
    apart {
        known: "память о посчитанном",
    }
}

/// Посчитанное заранее на равенство не влияет: его всегда можно посчитать снова.
impl PartialEq for SoundMontage {
    fn eq(&self, other: &Self) -> bool {
        self.pieces == other.pieces
    }
}

#[derive(Debug, PartialEq)]
struct SoundPiece {
    /// Клип целиком: скорость, обратный ход и громкость знает только он.
    clip: Clip,
    sound: PieceSound,
}

essence::essence! {
    struct SoundPiece { clip, sound }
}

#[derive(PartialEq)]
enum PieceSound {
    /// Файл или инструмент.
    Own {
        key: SoundKey,
        levels: Seen<Arc<Levels>>,
        /// Размах сильного удара среди всех кусков этого файла или клипов этого инструмента в монтаже. Ноль — в них тишина.
        full: f32,
    },
    /// Составной клип: внутри у него свой монтаж.
    Montage(Arc<SoundMontage>),
}

/// Звук, найденный для одного движения.
#[derive(Debug, PartialEq)]
pub struct TiedSound {
    /// Начало клипа, который движется.
    start: Time,
    /// Составные клипы, через которые движение слышит звук снаружи, от ближнего к дальнему.
    through: Vec<Clip>,
    montage: Arc<SoundMontage>,
}

essence::essence! {
    struct TiedSound { start, through, montage }
}

impl SoundMontage {
    fn level(&self, at: Time) -> f32 {
        self.level_among(&self.pieces.iter().collect::<Vec<_>>(), at)
    }

    /// Самый громкий из клипов, звучащих в этот момент.
    fn level_among(&self, pieces: &[&SoundPiece], at: Time) -> f32 {
        let levels = pieces.iter().map(|piece| piece.level(at));
        levels.fold(0.0, f32::max)
    }

    /// Клипы, которые звучат хоть где-то на отрезке.
    fn within(&self, start: Time, end: Time) -> Vec<&SoundPiece> {
        let pieces = self.pieces.iter();
        pieces
            .filter(|piece| piece.clip.start() <= end && piece.clip.end() > start)
            .collect()
    }

    fn files(&self, found: &mut Vec<(SoundKey, bool)>) {
        for piece in &self.pieces {
            piece.files(found);
        }
    }

    fn is_heard(&self) -> bool {
        self.pieces.iter().any(|piece| match &piece.sound {
            PieceSound::Own { levels, .. } => levels.peek().is_some(),
            PieceSound::Montage(inner) => inner.is_heard(),
        })
    }
}

/// Громкость монтажа через каждый [`LOOK_BACK`], по секундам. Секунду считают, когда её впервые спросят:
/// стена копий спрашивает громкость тысячи раз за кадр, и почти всё время одну и ту же.
#[derive(Debug, Default)]
struct KnownLevels(OnceLock<Box<[OnceLock<Second>]>>);

/// Шагов [`LOOK_BACK`] в секунде.
const IN_A_SECOND: usize = (TICKS_PER_SECOND / LOOK_BACK.ticks()) as usize;

type Second = Box<[f32; IN_A_SECOND]>;

impl SoundMontage {
    /// Громкость на шаге `step` от начала монтажа. За его краями тихо.
    fn level_on_step(&self, step: i64) -> f32 {
        let Ok(step) = usize::try_from(step) else {
            return 0.0;
        };
        let seconds = self.known.0.get_or_init(|| {
            let end = self.pieces.iter().map(|piece| piece.clip.end()).max();
            let count = end.map_or(0, |end| end.ticks() / TICKS_PER_SECOND + 1);
            (0..count).map(|_| OnceLock::new()).collect()
        });
        let Some(second) = seconds.get(step / IN_A_SECOND) else {
            return 0.0;
        };
        second.get_or_init(|| self.listen_to(step / IN_A_SECOND))[step % IN_A_SECOND]
    }

    fn listen_to(&self, second: usize) -> Second {
        let start = second as i64 * TICKS_PER_SECOND;
        let end = start.saturating_add(TICKS_PER_SECOND);
        let pieces = self.within(Time::from_ticks(start), Time::from_ticks(end));
        Box::new(std::array::from_fn(|step| {
            let at = Time::from_ticks(start + step as i64 * LOOK_BACK.ticks());
            self.level_among(&pieces, at)
        }))
    }
}

impl SoundPiece {
    fn files(&self, found: &mut Vec<(SoundKey, bool)>) {
        match &self.sound {
            PieceSound::Own { key, levels, .. } => found.push((*key, levels.peek().is_some())),
            PieceSound::Montage(inner) => inner.files(found),
        }
    }

    fn level(&self, at: Time) -> f32 {
        let clip = &self.clip;
        let is_sounding =
            clip.motion() != ClipMotion::Hold && at >= clip.start() && at < clip.end();
        if !is_sounding {
            return 0.0;
        }
        let level = match &self.sound {
            PieceSound::Own { key, levels, full } => match levels.get() {
                Some(levels) if *full > 0.0 => {
                    let heard = match key {
                        SoundKey::File(_) => clip.source_time_at(at),
                        // Инструмент слушали уже на его местах: скорость клипа в них есть.
                        SoundKey::Played(_) => clip.local_time(at),
                    };
                    (levels.at(heard) / full).min(1.0)
                }
                _ => 0.0,
            },
            PieceSound::Montage(inner) => inner.level(clip.source_time_at(at)),
        };
        level * clip.relative_loudness_at(clip.local_time(at))
    }
}

impl TiedSound {
    /// Самый сильный недавний удар с поправкой на то, сколько он уже затихает. `local` — время от
    /// начала клипа, `loud` отвечает, какой уровень считать заметным.
    pub fn strongest(&self, local: Time, fade: Time, loud: impl Fn(f32) -> f32) -> f32 {
        let now = self.heard_time(local);
        let from = Time::from_ticks(now.ticks().saturating_sub(fade.ticks()));
        let pieces = self.montage.within(from, now);
        if pieces.is_empty() {
            return 0.0;
        }
        let looks = fade.ticks() / LOOK_BACK.ticks();
        let echoes = (0..=looks).map(|look| {
            let ago = look * LOOK_BACK.ticks();
            let at = Time::from_ticks(now.ticks() - ago);
            let left = 1.0 - ago as f32 / fade.ticks().max(1) as f32;
            loud(self.montage.level_among(&pieces, at)) * left * left
        });
        echoes.fold(0.0, f32::max)
    }

    /// То же, что [`Self::strongest`], сразу для многих моментов клипа.
    pub fn strongest_along(
        &self,
        moments: impl Iterator<Item = Time>,
        fade: Time,
        loud: impl Fn(f32) -> f32,
    ) -> Vec<f32> {
        let looks = fade.ticks() / LOOK_BACK.ticks();
        let calm = |look: i64| {
            let ago = (look * LOOK_BACK.ticks()) as f32;
            let left = 1.0 - ago / fade.ticks().max(1) as f32;
            left * left
        };
        let calms: Vec<f32> = (0..=looks).map(calm).collect();
        let strongest = |local: Time| {
            let now = self.heard_time(local).ticks();
            let step = now.div_euclid(LOOK_BACK.ticks());
            let part = now.rem_euclid(LOOK_BACK.ticks()) as f32 / LOOK_BACK.ticks() as f32;
            // Соседние взгляды смотрят на соседние шаги: каждый шаг читается один раз.
            let mut later = self.montage.level_on_step(step.saturating_add(1));
            let echoes = calms.iter().zip(0_i64..).map(|(calm, look)| {
                let earlier = self.montage.level_on_step(step.saturating_sub(look));
                let level = earlier + (later - earlier) * part;
                later = earlier;
                loud(level) * calm
            });
            echoes.fold(0.0, f32::max)
        };
        moments.map(strongest).collect()
    }

    /// Есть ли в этом звуке хоть один ответ службы, а не только имена файлов.
    fn is_heard(&self) -> bool {
        self.montage.is_heard()
    }

    /// Момент клипа на часах того монтажа, где звучит музыка.
    fn heard_time(&self, local: Time) -> Time {
        let own = Time::from_ticks(self.start.ticks().saturating_add(local.ticks()));
        let through = self.through.iter();
        through.fold(own, |at, clip| clip.timeline_time_of(at))
    }

    /// Файлы и инструменты, которые звучат, пока на экране клип длиной `length`, и слышно ли их уже.
    pub fn files_within(&self, length: Time) -> Vec<(SoundKey, bool)> {
        let mut found = Vec::new();
        let (start, end) = (self.heard_time(Time::ZERO), self.heard_time(length));
        for piece in self.montage.within(start.min(end), start.max(end)) {
            piece.files(&mut found);
        }
        found
    }

    /// Файлы и инструменты, которые это движение слушает, и слышно ли их уже.
    pub fn files(&self) -> Vec<(SoundKey, bool)> {
        let mut found = Vec::new();
        self.montage.files(&mut found);
        found
    }
}

/// Что слушает звук: движение клипа или связь ручки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listener {
    Motion(MotionId),
    Lead(KeyframeParameter),
}

/// Чьё это ухо: клипа основы или клипа, каким его держит вид графики.
#[derive(Debug, Clone, Copy)]
struct EarPlace {
    sequence: SequenceId,
    look: Option<Id>,
    clip: ClipId,
    listener: Listener,
}

impl Listener {
    fn ear_mut(self, clip: &mut Clip) -> Option<&mut Ear> {
        match self {
            Self::Motion(motion) => clip.motions.get_mut(motion)?.kind_mut().ear_mut(),
            Self::Lead(parameter) => clip.lead_mut(parameter)?.ear_mut(),
        }
    }
}

impl Clip {
    fn ears(&self) -> impl Iterator<Item = (Listener, &Ear)> {
        let motions = self.motions().as_slice().iter();
        let motions = motions
            .filter_map(|motion| Some((Listener::Motion(motion.id()), motion.kind().ear()?)));
        let leads = self.leads();
        let leads =
            leads.filter_map(|(parameter, lead)| Some((Listener::Lead(parameter), lead.ear()?)));
        motions.chain(leads)
    }

    /// Звуки, под которые клип живёт, пока он на экране: их слушают его движения и связи, а ещё клипы, чьи ручки его ведут.
    pub fn listened_sounds(&self) -> Vec<SoundKey> {
        if !self.asks_others() {
            return Vec::new();
        }
        let length = self.timeline().duration();
        let own = self.ears().filter_map(|(_, ear)| ear.tied());
        let own = own.flat_map(|sound| sound.files_within(length));
        let own = own.map(|(sound, _)| sound);
        let leading = self.leads().flat_map(|(_, lead)| lead.tied());
        let leading = leading.flat_map(|knob| knob.clips());
        own.chain(leading.flat_map(Self::listened_sounds)).collect()
    }

    /// Держат ли связи клипа хоть один ответ о звуке, свой или ведущей ручки.
    pub(super) fn keeps_heard(&self) -> bool {
        self.asks_others()
            && (self
                .ears()
                .any(|(_, ear)| ear.tied().is_some_and(|tied| tied.is_heard()))
                || self
                    .leads()
                    .flat_map(|(_, lead)| lead.tied())
                    .any(|knob| knob.clips().any(Self::keeps_heard)))
    }

    /// Забывает ответы о звуке. Для остального всё прежнее: и просьбы, и найденные ведущие.
    fn forget_heard(&mut self) {
        let ears: Vec<Listener> = self.ears().map(|(listener, _)| listener).collect();
        for listener in ears {
            if let Some(ear) = listener.ear_mut(self) {
                ear.untie();
            }
        }
        let led: Vec<KeyframeParameter> = self.leads().map(|(parameter, _)| parameter).collect();
        for parameter in led {
            if let Some(lead) = self.lead_mut(parameter) {
                lead.change_tied_clips(Self::keeps_heard, Self::forget_heard);
            }
        }
    }
}

impl Project {
    /// Звуки, которые ждёт хоть одно движение и которых ещё никто не слушал.
    pub fn unheard_sounds(&self, knowledge: &Knowledge) -> Vec<SoundKey> {
        let mut wanted = Vec::new();
        for (_, ear) in self.ears() {
            let files = ear.tied().map(|tied| tied.files()).unwrap_or_default();
            for (file, _) in files {
                if !knowledge.heard().knows(file) && !wanted.contains(&file) {
                    wanted.push(file);
                }
            }
        }
        wanted
    }

    /// То же для движения, которое только примеряют.
    pub fn unheard_by(&self, clip: ClipId, ear: &Ear, knowledge: &Knowledge) -> Vec<SoundKey> {
        let place = (self.open_sequence(), clip);
        let found = self.sound_for(place, ear, knowledge, &mut HashMap::new());
        let files = found.map(|sound| sound.files()).unwrap_or_default();
        let files = files.into_iter().map(|(file, _)| file);
        files
            .filter(|file| !knowledge.heard().knows(*file))
            .collect()
    }

    /// Чей звук предложить клипу. `music` — дорожки с музыкой: под неё движутся чаще всего. Дальше —
    /// дорожка, которая звучит под клипом дольше других.
    pub fn sound_under(&self, clip: ClipId, music: &[super::TrackId]) -> EarSource {
        let Some(clip) = self.clip(clip) else {
            return EarSource::Everything;
        };
        let shared = |track: &Track| -> i64 {
            let clips = track
                .clips()
                .iter()
                .filter(|one| one.stream() == MediaKind::Audio);
            clips
                .map(|sound| {
                    let start = sound.start().max(clip.start()).ticks();
                    (sound.end().min(clip.end()).ticks() - start).max(0)
                })
                .sum()
        };
        let sounding = self
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Audio && shared(track) > 0);
        sounding
            .max_by_key(|track| (music.contains(&track.id()), shared(track)))
            .map_or(EarSource::Everything, |track| EarSource::Track(track.id()))
    }

    /// Отдаёт каждому движению под звук его звук: клип с музыкой могли сдвинуть, порезать или
    /// заменить.
    pub(super) fn tie_ears(&mut self, knowledge: &Knowledge) {
        let mut known = HashMap::new();
        let found: Vec<(EarPlace, TiedSound)> = self
            .ears()
            .filter_map(|(place, ear)| {
                let whose = (place.sequence, place.clip);
                let sound = self.sound_for(whose, ear, knowledge, &mut known)?;
                // Закрытый монтаж делят снимки истории: копия снимается, только когда звук и правда
                // стал другим.
                let is_same = ear.tied().is_some_and(|tied| **tied == sound);
                (!is_same).then_some((place, sound))
            })
            .collect();
        for (place, sound) in found {
            let clip = match place.look {
                Some(look) => self.look_clip_mut(place.sequence, look, place.clip),
                None => self.clip_in_mut(place.sequence, place.clip),
            };
            if let Some(ear) = clip.and_then(|clip| place.listener.ear_mut(clip)) {
                ear.tie(sound);
            }
        }
    }

    /// Идёт ли хоть один клип под звук.
    pub fn listens(&self) -> bool {
        self.ears().next().is_some()
    }

    /// Уши всех монтажей и всех видов графики.
    fn ears(&self) -> impl Iterator<Item = (EarPlace, &Ear)> {
        let base = self.sequences().flat_map(|(sequence, montage)| {
            let clips = montage.asking_clips();
            clips.map(move |clip| ((sequence, None), clip))
        });
        let looks = self.compounds().iter().flat_map(|entry| {
            let sequence = SequenceId::Compound(entry.id());
            entry.looks().iter().flat_map(move |look| {
                let clips = look.clips().filter(|clip| clip.asks_others());
                clips.map(move |clip| ((sequence, Some(look.id())), clip))
            })
        });
        base.chain(looks).flat_map(|((sequence, look), clip)| {
            clip.ears().map(move |(listener, ear)| {
                let place = EarPlace {
                    sequence,
                    look,
                    clip: clip.id(),
                    listener,
                };
                (place, ear)
            })
        })
    }

    /// Вид графики держит свой клип таким, каким его видели при правке, вместе с услышанным. Ведущие, найденные тогда,
    /// остаются: по ним связь, потерявшая ведущую, становится ключами. Звук под ними забывают.
    pub(super) fn forget_heard_in_looks(&mut self) {
        for clip in self.look_clips_where(Clip::keeps_heard) {
            clip.forget_heard();
        }
    }

    fn sound_for(
        &self,
        (sequence, clip): (SequenceId, ClipId),
        ear: &Ear,
        knowledge: &Knowledge,
        known: &mut HashMap<KnownKey, Arc<SoundMontage>>,
    ) -> Option<TiedSound> {
        let start = self.clip_in(sequence, clip)?.start();
        let (through, from) = match ear.from {
            EarSource::Track(track) => self.way_to_track(sequence, track).map_or_else(
                || (Vec::new(), EarSource::Everything),
                |way| (way, ear.from),
            ),
            EarSource::Everything => (Vec::new(), EarSource::Everything),
        };
        let listened = match from {
            EarSource::Track(track) => self.sequence_of_track(track)?,
            EarSource::Everything => sequence,
        };
        let key = (
            listened,
            from,
            [ear.low.to_bits(), ear.high.to_bits()],
            ear.hears,
        );
        let montage = match known.get(&key) {
            Some(montage) => montage.clone(),
            None => {
                let inside = &mut Vec::new();
                let montage = self.sound_montage(listened, (from, ear), knowledge, inside);
                let montage = Arc::new(montage);
                known.insert(key, montage.clone());
                montage
            }
        };
        Some(TiedSound {
            start,
            through,
            montage,
        })
    }

    /// Составные клипы, через которые из монтажа `inside` слышна дорожка `track`. Пусто — она в том
    /// же монтаже, `None` — оттуда её не слышно. Составной клип может стоять в монтаже не один раз:
    /// слышно то место, где он стоит первым.
    fn way_to_track(&self, inside: SequenceId, track: super::TrackId) -> Option<Vec<Clip>> {
        let target = self.sequence_of_track(track)?;
        let mut waiting = vec![(inside, Vec::new())];
        let mut seen = Vec::new();
        while let Some((sequence, way)) = waiting.pop() {
            if sequence == target {
                return Some(way);
            }
            if seen.contains(&sequence) {
                continue;
            }
            seen.push(sequence);
            let SequenceId::Compound(compound) = sequence else {
                continue;
            };
            for (outer, montage) in self.sequences() {
                let mut shown: Vec<&Clip> = montage
                    .clips()
                    .filter(|clip| clip.compound() == Some(compound))
                    .collect();
                shown.sort_by_key(|clip| clip.start().ticks());
                if let Some(first) = shown.first() {
                    let mut way = way.clone();
                    way.push((*first).clone());
                    waiting.push((outer, way));
                }
            }
        }
        None
    }

    fn sequence_of_track(&self, track: super::TrackId) -> Option<SequenceId> {
        let mut sequences = self.sequences();
        sequences
            .find(|(_, montage)| montage.tracks().iter().any(|own| own.id() == track))
            .map(|(sequence, _)| sequence)
    }

    /// Звук монтажа. Выключенная дорожка тоже слышна: по немой копии ударных водят движение, а
    /// зритель слышит совсем другое.
    fn sound_montage(
        &self,
        sequence: SequenceId,
        (from, ear): (EarSource, &Ear),
        knowledge: &Knowledge,
        inside: &mut Vec<SequenceId>,
    ) -> SoundMontage {
        let Some(montage) = self.montage(sequence) else {
            return SoundMontage::default();
        };
        inside.push(sequence);
        let is_wanted = |track: &&Track| {
            track.kind() == TrackKind::Audio
                && [EarSource::Everything, EarSource::Track(track.id())].contains(&from)
        };
        let tracks = montage.tracks().iter().filter(is_wanted);
        let clips = tracks.flat_map(Track::clips);
        let mut pieces = Vec::new();
        for clip in clips.filter(|clip| clip.stream() == MediaKind::Audio) {
            let sound = match clip.content() {
                ClipContent::Media(media) => {
                    let Some(source) = self.media_source(*media) else {
                        continue;
                    };
                    PieceSound::heard(source.content_key().into(), ear, knowledge)
                }
                ClipContent::Instrument(_) => {
                    // Чего инструмент не играет, того и не слышно.
                    let Some(played) = self.played_key(clip) else {
                        continue;
                    };
                    PieceSound::heard(played.into(), ear, knowledge)
                }
                ClipContent::Compound(compound) => {
                    let inner = SequenceId::Compound(*compound);
                    // Составной клип внутри самого себя не бывает, но испорченный файл не должен
                    // увести в бесконечность.
                    if inside.contains(&inner) {
                        continue;
                    }
                    let whole = (EarSource::Everything, ear);
                    let montage = self.sound_montage(inner, whole, knowledge, inside);
                    PieceSound::Montage(Arc::new(montage))
                }
                ClipContent::Text { .. }
                | ClipContent::Simulation(_)
                | ClipContent::Matter
                | ClipContent::Shape(_)
                | ClipContent::Adjustment
                | ClipContent::Group { .. }
                | ClipContent::Force => {
                    continue;
                }
            };
            pieces.push(SoundPiece {
                clip: clip.clone(),
                sound,
            });
        }
        inside.pop();
        weigh(&mut pieces);
        SoundMontage {
            pieces,
            known: KnownLevels::default(),
        }
    }
}

/// Файл и то, что сыграл инструмент, описаны по-разному: в сообщении об ошибке видно, что из них что.
impl fmt::Debug for PieceSound {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut words = match self {
            Self::Montage(montage) => return out.debug_tuple("Montage").field(montage).finish(),
            Self::Own { key, .. } => match key {
                SoundKey::File(file) => {
                    let mut words = out.debug_struct("File");
                    words.field("file", file);
                    words
                }
                SoundKey::Played(key) => {
                    let mut words = out.debug_struct("Played");
                    words.field("key", key);
                    words
                }
            },
        };
        if let Self::Own { levels, full, .. } = self {
            words.field("levels", levels).field("full", full);
        }
        words.finish()
    }
}

impl essence::Essence for PieceSound {
    fn tell(&self, words: &mut essence::Words<'_>) {
        match self {
            // Ключ — счётчик нынешнего запуска, после перезапуска он другой. Чей это звук, говорит клип рядом, а каким он стал — громкость.
            Self::Own {
                key: _,
                levels,
                full,
            } => {
                words.word("Own");
                words.open();
                words.field("levels", levels);
                words.field("full", full);
                words.close();
            }
            Self::Montage(montage) => {
                words.word("Montage");
                montage.tell(words);
            }
        }
    }
}

impl PieceSound {
    fn heard(key: SoundKey, ear: &Ear, knowledge: &Knowledge) -> Self {
        let told = knowledge.heard();
        let told = told.levels(key, (ear.low, ear.high), ear.hears);
        Self::Own {
            key,
            levels: knowledge.admit(told, || Question::Sound(key)),
            full: 0.0,
        }
    }
}

/// Чьи куски судят вместе: разрез песни не должен ничего менять.
#[derive(PartialEq, Eq, Hash)]
enum Loud {
    File(MediaContentKey),
    Instrument(InstrumentId),
}

impl SoundPiece {
    fn judged_with(&self) -> Option<Loud> {
        match &self.sound {
            PieceSound::Own { key, .. } => match key {
                SoundKey::File(file) => Some(Loud::File(*file)),
                SoundKey::Played(_) => {
                    let own = self.clip.performance()?;
                    Some(Loud::Instrument(own.instrument()))
                }
            },
            PieceSound::Montage(_) => None,
        }
    }
}

/// Узнаёт, какой удар считать сильным.
fn weigh(pieces: &mut [SoundPiece]) {
    let mut parts: HashMap<MediaContentKey, Vec<TimeSpan>> = HashMap::new();
    for piece in pieces.iter() {
        if let Some(Loud::File(file)) = piece.judged_with() {
            parts
                .entry(file)
                .or_default()
                .push(piece.clip.source_range());
        }
    }
    let mut loud: HashMap<Loud, f32> = HashMap::new();
    for piece in pieces.iter() {
        let (Some(whose), PieceSound::Own { levels, .. }) = (piece.judged_with(), &piece.sound)
        else {
            continue;
        };
        let own = |levels: &Arc<Levels>| match &whose {
            Loud::File(file) => levels.full_within(parts.get(file)?),
            Loud::Instrument(_) => {
                levels.full_within(&[TimeSpan::new(Time::ZERO, piece.clip.duration())])
            }
        };
        let full = levels.peek().and_then(own).unwrap_or(0.0);
        let known = loud.entry(whose).or_default();
        *known = known.max(full);
    }
    for piece in pieces {
        let own = piece.judged_with().and_then(|whose| loud.get(&whose));
        if let (Some(own), PieceSound::Own { full, .. }) = (own.copied(), &mut piece.sound) {
            *full = own;
        }
    }
}

/// Одинаковым просьбам звук собирается один раз.
type KnownKey = (SequenceId, EarSource, [u32; 2], crate::model::ear::Hears);

#[cfg(test)]
#[path = "ears_tests.rs"]
mod tests;
