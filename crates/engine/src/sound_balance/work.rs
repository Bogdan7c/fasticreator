//! Расчёт баланса: какие настройки поставить, чтобы голоса звучали ровно, музыка лежала под
//! ними, а весь ролик вышел нужной громкости.
//!
//! Ничего не применяет: отдаёт обычные команды монтажа. Громкость меряется настоящим
//! сведением, тем же, что играет плеер и пишет экспорт.
use super::Watch;
use crate::automation::{Hearing, SoundAutomation, VOICE_LUFS, hear_out};
use crate::editor::{EditorCommand, Rehearsal};
use crate::effect_permits::EffectPermits;
use crate::model::ids::{MediaId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::project::{Place, Project, TrackKind, TrackState};
use crate::model::sound_care::{Ducking, SoundRole};
use crate::model::sound_mix::Volume;
use crate::plan::PlaybackPlan;
use crate::shelves::Shelves;
use crate::timeline::build_timeline;
use media_engine::audio::AudioMixer;
use media_engine::error::EngineError;
use media_engine::timeline::{GainCurve, Timeline};
use std::collections::HashSet;

/// Музыка, пока никто не говорит: чуть тише голоса. Под словами её опускает приглушение.
const MUSIC_LUFS: f64 = VOICE_LUFS - 6.0;
/// Запас под пределом: при сжатии для показа пики подрастают и без него трещат.
const PEAK_CEILING_DB: f64 = -1.0;
/// Меряют с этим запасом, чтобы лимитер не вмешался и не занизил результат.
const HEADROOM_DB: f64 = -12.0;
/// Точнее этого разницу не слышно.
const CLOSE_ENOUGH_LU: f64 = 0.1;
/// Лимитер съедает часть прибавки, поэтому громкость подбирают с проверкой. Больше стольких
/// проверок не нужно: дальше упирается сам материал.
const FITTINGS: usize = 3;
/// Дорожки меряют одновременно, но не все сразу: каждой нужен свой разбор файлов.
const TRACKS_AT_ONCE: usize = 4;

/// Монтаж, который просили сбалансировать, и всё, что о нём уже известно.
#[derive(Clone)]
pub struct Montage {
    /// Хранимый документ: у главного монтажа звук один, в каком бы формате на него ни смотрели.
    pub document: Project,
    pub knowledge: Knowledge,
    pub offline: HashSet<MediaId>,
    /// Где лежит очищенный звук: громкость считается по тому, что слышно в плеере.
    pub shelves: Shelves,
}

impl Montage {
    /// Каким документ стал бы после этих команд.
    fn after(&self, commands: impl IntoIterator<Item = EditorCommand>) -> Project {
        Rehearsal::of(&self.document, Place::MAIN, commands, &self.knowledge).into_document()
    }
}

/// Каждая фраза звучит с одной громкостью.
const FULLY_EVEN: f32 = 100.0;

/// Готовый баланс.
#[derive(Debug, PartialEq)]
pub struct Balanced {
    /// Одна правка на весь баланс. Пусто — всё уже стоит как надо.
    pub commands: Vec<EditorCommand>,
    /// Громкость ролика с этими настройками.
    pub loudness: f64,
}

#[derive(Debug, PartialEq)]
pub enum Unbalanced {
    /// В монтаже нечего слушать.
    Silent,
    Failed(EngineError),
}

impl From<EngineError> for Unbalanced {
    fn from(error: EngineError) -> Self {
        Self::Failed(error)
    }
}

/// Считает баланс под громкость `target`, LUFS. В `hearing` остаётся и то, что пришлось дослушать: второй раз эти файлы не читают.
pub fn balance(
    montage: Montage,
    target: f64,
    hearing: &mut Hearing,
    watch: &Watch<'_>,
) -> Result<Balanced, Unbalanced> {
    let mut draft = Draft::new(montage, target, hearing);
    draft.listen(watch)?;
    draft.even_voices()?;
    draft.place_tracks(watch)?;
    let loudness = draft.fit_master(watch)?;
    Ok(Balanced {
        commands: draft.commands,
        loudness,
    })
}

/// Копия монтажа, на которой примеряют настройки, и команды, которые к ним приводят.
struct Draft<'a> {
    order: Montage,
    target: f64,
    hearing: &'a mut Hearing,
    commands: Vec<EditorCommand>,
}

impl<'a> Draft<'a> {
    fn new(mut order: Montage, target: f64, hearing: &'a mut Hearing) -> Self {
        // Соло включают, чтобы послушать одну дорожку, а ровняется весь ролик.
        let soloed = order
            .document
            .tracks()
            .iter()
            .filter(|track| track.mix().solo);
        let heard_all: Vec<_> = soloed
            .map(|track| EditorCommand::SetTrackState {
                track: track.id(),
                state: TrackState::Solo(false),
            })
            .collect();
        // Это только примерка: у самого документа соло остаётся, и в команды оно не попадает.
        order.document = order.after(heard_all);
        Self {
            order,
            target,
            hearing,
            commands: Vec::new(),
        }
    }

    fn plan(&self) -> Result<PlaybackPlan, EngineError> {
        // Громкость бывает и ведомой: её ведёт звук соседней дорожки.
        PlaybackPlan::snapshot(&self.order.knowledge.hear(&self.order.document))
            .map_err(|error| EngineError::InvalidRequest(error.to_string()))
    }

    /// Дослушивает файлы, до которых редактор ещё не дошёл.
    fn listen(&mut self, watch: &Watch<'_>) -> Result<(), EngineError> {
        let plan = self.plan()?;
        hear_out(self.hearing, &plan, watch.stop_flag())
    }

    fn automation(&self) -> Result<SoundAutomation, EngineError> {
        Ok(SoundAutomation::of(&self.plan()?, self.hearing))
    }

    fn timeline(&self) -> Result<Timeline, EngineError> {
        let plan = self.plan()?;
        let automation = SoundAutomation::of(&plan, self.hearing);
        Ok(build_timeline(
            &plan,
            &self.order.offline,
            &automation,
            &self.order.shelves,
            // Баланс считает звук: эффекты картинки ему не нужны.
            &EffectPermits::default(),
        ))
    }

    /// Голоса звучат ровно. Ползунок, который уже двигали рукой, остаётся как есть.
    fn even_voices(&mut self) -> Result<(), EngineError> {
        let automation = self.automation()?;
        let tracks = self.order.document.tracks().iter();
        let voices = tracks.filter(|track| {
            automation.role(track.id()) == Some(SoundRole::Voice) && !track.locked()
        });
        let clips: Vec<_> = voices
            .flat_map(|track| track.clips())
            .filter(|clip| clip.has_own_voice() && !clip.voice_care().is_even_needed())
            .map(|clip| (clip.id(), clip.voice_care().with_evenness(FULLY_EVEN)))
            .collect();
        for (clip, care) in clips {
            self.try_out(EditorCommand::SetClipVoiceCare { clip, care });
        }
        Ok(())
    }

    /// Ставит громкость дорожек с голосом и музыкой. Звуки не трогает: удар и шорох и должны
    /// различаться по громкости.
    fn place_tracks(&mut self, watch: &Watch<'_>) -> Result<(), EngineError> {
        let automation = self.automation()?;
        let timeline = self.timeline()?;
        let heard = |track: TrackId| {
            let mut tracks = timeline.audio_tracks.iter();
            tracks.any(|known| known.id == track.value() && known.gain > 0.0)
        };
        let tracks = self.order.document.tracks().iter();
        let placed: Vec<(TrackId, SoundRole)> = tracks
            .filter(|track| track.kind() == TrackKind::Audio && heard(track.id()))
            .filter_map(|track| Some((track.id(), automation.role(track.id())?)))
            .filter(|(_, role)| *role != SoundRole::Effects)
            .collect();
        let is_spoken = placed.iter().any(|(_, role)| *role == SoundRole::Voice);
        // Без голоса музыке не под чем лежать: хватит громкости всего ролика.
        let placed = if is_spoken { placed } else { Vec::new() };
        watch.expect(placed.len() + FITTINGS);
        for group in placed.chunks(TRACKS_AT_ONCE) {
            for ((track, role), loudness) in group.iter().zip(measure(&timeline, group, watch)) {
                if let Some(loudness) = loudness? {
                    self.place(*track, *role, loudness);
                }
            }
        }
        Ok(())
    }

    fn place(&mut self, track: TrackId, role: SoundRole, loudness: f64) {
        let wanted = match role {
            SoundRole::Voice => VOICE_LUFS,
            SoundRole::Music | SoundRole::Effects => MUSIC_LUFS,
        };
        let state = TrackState::Volume(Volume::from_db(wanted - loudness));
        self.try_out(EditorCommand::SetTrackState { track, state });
        let mut tracks = self.order.document.tracks().iter();
        let gives_way = tracks.any(|known| known.id() == track && known.mix().ducking.is_on());
        if role == SoundRole::Music && !gives_way {
            let state = TrackState::Ducking(Ducking::USUAL);
            self.try_out(EditorCommand::SetTrackState { track, state });
        }
    }

    /// Примеряет команду. Запоминается она, если что-то поменяла: отказ и повтор прежнего в баланс не входят.
    fn try_out(&mut self, command: EditorCommand) {
        let tried = self.order.after([command.clone()]);
        if tried != self.order.document {
            self.order.document = tried;
            self.commands.push(command);
        }
    }

    /// Доводит громкость всего ролика до заказанной и отвечает, какой она вышла.
    fn fit_master(&mut self, watch: &Watch<'_>) -> Result<f64, Unbalanced> {
        let before = self.order.document.project_settings();
        let mut timeline = self.timeline()?;
        timeline.master.gain = Volume::from_db(HEADROOM_DB).gain();
        timeline.master.ceiling = 1.0;
        let quiet = integrated(&timeline, watch)?.ok_or(Unbalanced::Silent)?;
        let mut loudness = quiet - HEADROOM_DB;
        let target = self.target;
        let ceiling = Volume::from_db(PEAK_CEILING_DB);
        let mut master = Volume::from_db(target - loudness);
        timeline.master.ceiling = ceiling.gain();
        for fitting in 1..FITTINGS {
            timeline.master.gain = master.gain();
            loudness = integrated(&timeline, watch)?.ok_or(Unbalanced::Silent)?;
            let missing = target - loudness;
            let next = Volume::from_db(master.db() + missing);
            let is_last = fitting + 1 == FITTINGS;
            if missing.abs() < CLOSE_ENOUGH_LU || next == master || is_last {
                break;
            }
            master = next;
        }
        let audio = before.audio().with_master(master).with_ceiling(ceiling);
        let edits = before.with_audio(audio).edits_since(before);
        if !edits.is_empty() {
            self.commands
                .push(EditorCommand::EditProjectSettings { edits });
        }
        Ok(loudness)
    }
}

/// Громкость каждой дорожки самой по себе: без её ползунка, без приглушения и без соседей.
fn measure(
    timeline: &Timeline,
    tracks: &[(TrackId, SoundRole)],
    watch: &Watch<'_>,
) -> Vec<Result<Option<f64>, EngineError>> {
    std::thread::scope(|scope| {
        let workers: Vec<_> = tracks
            .iter()
            .map(|(track, _)| {
                let alone = alone(timeline, *track);
                scope.spawn(move || {
                    let quiet = integrated(&alone, watch)?;
                    Ok(quiet.map(|loudness| loudness - HEADROOM_DB))
                })
            })
            .collect();
        let results = workers.into_iter().map(|worker| {
            let crashed = |_| Err(EngineError::InvalidRequest("замер дорожки упал".to_owned()));
            worker.join().unwrap_or_else(crashed)
        });
        results.collect()
    })
}

fn alone(timeline: &Timeline, track: TrackId) -> Timeline {
    let mut alone = timeline.clone();
    for known in &mut alone.audio_tracks {
        let is_measured = known.id == track.value();
        known.gain = if is_measured { 1.0 } else { 0.0 };
        known.automation = GainCurve::default();
    }
    alone.master.gain = Volume::from_db(HEADROOM_DB).gain();
    alone.master.ceiling = 1.0;
    alone
}

/// Сводит весь монтаж и отвечает его громкостью. `None` — в нём тишина. О клипах, которые не
/// читаются, уже сказал плеер: здесь они просто молчат, как и в нём.
fn integrated(timeline: &Timeline, watch: &Watch<'_>) -> Result<Option<f64>, EngineError> {
    let format = timeline.audio;
    let rate = i64::from(format.sample_rate);
    let length = (timeline.duration.as_secs_f64() * rate as f64) as i64;
    let mut mixer = AudioMixer::new();
    let mut second = vec![0.0; format.sample_rate as usize * usize::from(format.channels)];
    let mut start = 0;
    while start < length {
        if watch.is_stopped() {
            return Err(EngineError::Cancelled);
        }
        mixer.mix(timeline, format, start, &mut second);
        start += rate;
        watch.advance(rate as f32 / length as f32);
    }
    Ok(mixer.take_levels().loudness.integrated)
}
