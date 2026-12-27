//! Что слышит движение клипа: звук монтажа, разложенный по времени этого монтажа.
//!
//! Клип помнит только просьбу: «бас с такой-то дорожки». Здесь проект находит для неё звук и отдаёт
//! его клипу после каждой правки и после каждого прослушанного файла. Дальше клип отвечает сам.
use super::{Clip, ClipContent, ClipMotion, Project, SequenceId, Track, TrackKind};
use crate::model::{
    ear::{Ear, EarSource, HeardSounds, Levels},
    ids::{ClipId, MotionId},
    keyframe::KeyframeParameter,
    media::{MediaContentKey, MediaKind},
    time::{TICKS_PER_SECOND, Time, TimeSpan},
};
use std::{
    collections::HashMap,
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

#[derive(Debug, PartialEq)]
enum PieceSound {
    File {
        file: MediaContentKey,
        /// `None` — файл ещё не прослушан или не читается.
        levels: Option<Arc<Levels>>,
        /// Размах сильного удара среди всех кусков этого файла в монтаже. Ноль — в них тишина.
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

    fn files(&self, found: &mut Vec<(MediaContentKey, bool)>) {
        for piece in &self.pieces {
            piece.files(found);
        }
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
    fn files(&self, found: &mut Vec<(MediaContentKey, bool)>) {
        match &self.sound {
            PieceSound::File { file, levels, .. } => found.push((*file, levels.is_some())),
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
        let source = clip.source_time_at(at);
        let level = match &self.sound {
            PieceSound::File { levels, full, .. } => match levels {
                Some(levels) if *full > 0.0 => (levels.at(source) / full).min(1.0),
                _ => 0.0,
            },
            PieceSound::Montage(inner) => inner.level(source),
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

    /// Момент клипа на часах того монтажа, где звучит музыка.
    fn heard_time(&self, local: Time) -> Time {
        let own = Time::from_ticks(self.start.ticks().saturating_add(local.ticks()));
        let through = self.through.iter();
        through.fold(own, |at, clip| clip.timeline_time_of(at))
    }

    /// Файлы, которые звучат, пока на экране клип длиной `length`, и слышно ли их уже.
    pub fn files_within(&self, length: Time) -> Vec<(MediaContentKey, bool)> {
        let mut found = Vec::new();
        let (start, end) = (self.heard_time(Time::ZERO), self.heard_time(length));
        for piece in self.montage.within(start.min(end), start.max(end)) {
            piece.files(&mut found);
        }
        found
    }

    /// Файлы, которые это движение слушает, и слышно ли их уже.
    pub fn files(&self) -> Vec<(MediaContentKey, bool)> {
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

/// Чьё это ухо.
type EarPlace = (SequenceId, ClipId, Listener);

impl Listener {
    fn ear(self, clip: &Clip) -> Option<&Ear> {
        match self {
            Self::Motion(motion) => clip.motions().get(motion)?.kind().ear(),
            Self::Lead(parameter) => clip.lead(parameter)?.ear(),
        }
    }

    fn ear_mut(self, clip: &mut Clip) -> Option<&mut Ear> {
        match self {
            Self::Motion(motion) => clip.motions.get_mut(motion)?.kind_mut().ear_mut(),
            Self::Lead(parameter) => clip.lead_mut(parameter)?.ear_mut(),
        }
    }
}

impl Project {
    /// Запоминает, что услышано в файлах, и раздаёт это движениям. Правкой это не считается: в файл
    /// проекта не идёт.
    pub fn hear(&mut self, sounds: HeardSounds) {
        self.heard = sounds;
        self.tie_together();
    }

    pub const fn heard(&self) -> &HeardSounds {
        &self.heard
    }

    /// Файлы, которые ждёт хоть одно движение и которых ещё никто не слушал.
    pub fn unheard_sounds(&self) -> Vec<MediaContentKey> {
        let mut wanted = Vec::new();
        for (_, ear) in self.ears() {
            let files = ear.tied().map(|tied| tied.files()).unwrap_or_default();
            for (file, _) in files {
                if !self.heard.knows(file) && !wanted.contains(&file) {
                    wanted.push(file);
                }
            }
        }
        wanted
    }

    /// Файлы, которых ещё никто не слушал, для движения, которое только примеряют.
    pub fn unheard_by(&self, clip: ClipId, ear: &Ear) -> Vec<MediaContentKey> {
        let found = self.sound_for((self.open_sequence(), clip), ear, &mut HashMap::new());
        let files = found.map(|sound| sound.files()).unwrap_or_default();
        let files = files.into_iter().map(|(file, _)| file);
        files.filter(|file| !self.heard.knows(*file)).collect()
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

    /// Доводит до порядка всё, что клипы берут у других: звук, под который они идут, и ручки, которые
    /// их ведут. Вызывается после любой правки.
    pub fn tie_together(&mut self) {
        self.drop_lost_parents_everywhere();
        self.tie_outside();
        self.tie_ears();
        self.tie_leads();
        // Ручку внутри могла вести другая: снаружи показывают то, что она отдала.
        self.tie_outside();
    }

    /// Отдаёт каждому движению под звук его звук: клип с музыкой могли сдвинуть, порезать или
    /// заменить.
    fn tie_ears(&mut self) {
        let mut known = HashMap::new();
        let found: Vec<(EarPlace, TiedSound)> = self
            .ears()
            .filter_map(|(place, ear)| {
                let (sequence, clip, _) = place;
                Some((place, self.sound_for((sequence, clip), ear, &mut known)?))
            })
            .collect();
        for ((sequence, clip, listener), sound) in found {
            let shown = |ear: &Ear| ear.tied().is_some_and(|tied| **tied == sound);
            let is_same = self
                .clip_in(sequence, clip)
                .and_then(|clip| listener.ear(clip))
                .is_some_and(shown);
            if is_same {
                continue;
            }
            // Закрытый монтаж делят снимки истории: копия снимается, только когда звук и правда
            // стал другим.
            let ear = self
                .clip_in_mut(sequence, clip)
                .and_then(|clip| listener.ear_mut(clip));
            if let Some(ear) = ear {
                ear.tie(sound);
            }
        }
    }

    fn ears(&self) -> impl Iterator<Item = (EarPlace, &Ear)> {
        self.sequences().flat_map(|(sequence, montage)| {
            montage.clips().flat_map(move |clip| {
                let motions = clip.motions().as_slice().iter();
                let motions = motions.filter_map(|motion| {
                    Some((Listener::Motion(motion.id()), motion.kind().ear()?))
                });
                let leads = clip.leads();
                let leads = leads
                    .filter_map(|(parameter, lead)| Some((Listener::Lead(parameter), lead.ear()?)));
                let ears = motions.chain(leads);
                ears.map(move |(listener, ear)| ((sequence, clip.id(), listener), ear))
            })
        })
    }

    fn sound_for(
        &self,
        (sequence, clip): (SequenceId, ClipId),
        ear: &Ear,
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
                let montage = Arc::new(self.sound_montage(listened, from, ear, &mut Vec::new()));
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
        from: EarSource,
        ear: &Ear,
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
                    let file = source.content_key();
                    PieceSound::File {
                        file,
                        levels: self.heard.levels(file, (ear.low, ear.high), ear.hears),
                        full: 0.0,
                    }
                }
                ClipContent::Compound(compound) => {
                    let inner = SequenceId::Compound(*compound);
                    // Составной клип внутри самого себя не бывает, но испорченный файл не должен
                    // увести в бесконечность.
                    if inside.contains(&inner) {
                        continue;
                    }
                    let montage = self.sound_montage(inner, EarSource::Everything, ear, inside);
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

/// Узнаёт, какой удар считать сильным. Куски одного файла судят вместе: разрез песни не должен
/// ничего менять.
fn weigh(pieces: &mut [SoundPiece]) {
    let mut parts: HashMap<MediaContentKey, Vec<TimeSpan>> = HashMap::new();
    for piece in pieces.iter() {
        if let PieceSound::File { file, .. } = &piece.sound {
            parts
                .entry(*file)
                .or_default()
                .push(piece.clip.source_range());
        }
    }
    for piece in pieces {
        if let PieceSound::File { file, levels, full } = &mut piece.sound {
            let levels = levels.as_ref();
            let found = levels.and_then(|levels| levels.full_within(parts.get(file)?));
            *full = found.unwrap_or(0.0);
        }
    }
}

/// Одинаковым просьбам звук собирается один раз.
type KnownKey = (SequenceId, EarSource, [u32; 2], crate::model::ear::Hears);

#[cfg(test)]
#[path = "ears_tests.rs"]
mod tests;
