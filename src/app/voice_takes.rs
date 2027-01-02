//! Готовый дубль голоса: встаёт туда, где его говорили, или остаётся файлом, и человек знает где.
//!
//! Адрес записан, когда запись начали. Пока человек говорил, а диск дописывал, ветку могли убрать, монтаж — удалить, а проект — закрыть. В чужое место дубль не встаёт никогда.
use super::{
    EditorApp,
    voice_recording::{VoiceRecording, is_take},
};
use crate::{
    editor::{CommandOutcome, EditorCommand},
    engine::{ports::input::engine_failed, to_project_time},
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{OtherTakes, Project, TakePlace},
    },
    terminal::say,
    ui::notices::{self, VoiceTrouble},
};
use kernel::reasons;
use media_engine::{
    error::EngineError,
    recording::{RecordingPhase, Take, TakePart},
    time::MediaTime,
};
use protocol::{ObjectId, Refusal, RefusalCode, window::VoiceRecordingEnd};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Которая это запись по счёту с запуска окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TakeTurn(u64);

/// Какой дубль сказан позже. Встают они и не по порядку: прежний файл диск мог дописать последним. Дубли прошлых запусков старше всех здешних.
#[derive(Debug, Default)]
pub(super) struct TakeTurns {
    begun: u64,
    of_files: HashMap<PathBuf, TakeTurn>,
}

impl TakeTurns {
    pub(super) const fn next(&mut self) -> TakeTurn {
        self.begun += 1;
        TakeTurn(self.begun)
    }

    fn note(&mut self, take: &Take, turn: TakeTurn) {
        let files = take.parts.iter().map(|part| (part.path.clone(), turn));
        self.of_files.extend(files);
    }

    fn is_newer(&self, file: &str, than: TakeTurn) -> bool {
        let known = self.of_files.get(Path::new(file));
        known.is_some_and(|turn| *turn > than)
    }

    /// Остальные дубли монтажа глазами этого.
    fn others(&self, document: &Project, own: TakeTurn) -> OtherTakes {
        let is_newer = |file: &str| is_take(file) && self.is_newer(file, own);
        OtherTakes {
            older: document.voice_takes(|file| is_take(file) && !is_newer(file)),
            newer: document.voice_takes(is_newer),
        }
    }
}

/// Почему дубль не встал на монтаж.
enum KeptAside {
    /// Проект, в который его говорили, закрыли.
    ProjectClosed,
    /// Ветки или монтажа больше нет.
    PlaceGone,
    /// Правку не приняли: причина уже сказана человеку.
    Refused,
    /// Программа, которая записывала, лишилась права: вот чем отказано.
    RightTaken(Refusal),
    /// Сказанное короче одного кадра: клипа из него не выйдет.
    ShorterThanFrame,
}

impl EditorApp {
    /// Запись не нужна. Слушать устройство перестаёт не сразу, и до тех пор она уходит той же дорогой, что и остановленная: индикатор горит, а второй рядом не начать. Сказали что-нибудь в
    /// самый последний миг — дубль из неё всё-таки будет.
    pub(super) fn let_voice_go(&mut self, mut voice: VoiceRecording) {
        voice.abandon();
        if !voice.is_gone() {
            self.leaving_voices.push(voice);
        }
    }

    /// Записи, с которыми ещё не кончено: идущая и те, что уходят.
    pub(super) fn voices(&self) -> impl Iterator<Item = &VoiceRecording> {
        self.voice.iter().chain(&self.leaving_voices)
    }

    /// Сколько сказанного ещё не на диске: закройся программа сейчас, его не станет. `None` — записано всё.
    pub(super) fn unsaved_voice(&self) -> Option<MediaTime> {
        let unsaved = self.voices().filter_map(VoiceRecording::unsaved);
        unsaved.reduce(MediaTime::saturating_add)
    }

    /// Записи, которых окно не дождалось: файл дописался — дубль встаёт на место, как встал бы и сразу. Окно будит сама запись: и когда закрыт микрофон, и когда дописан файл. Кадра для этого
    /// не нужно: закрытие окна зовёт её и само.
    pub(super) fn follow_leaving_voices(&mut self) {
        // Отменённой место не нужно: её держат ради микрофона, и жест ей не помеха.
        self.leaving_voices.retain(|voice| !voice.is_gone());
        if self.controller.gesture_active() {
            return;
        }
        for voice in std::mem::take(&mut self.leaving_voices) {
            match voice.phase() {
                // Пустой дубль отменённой записи уберёт она сама.
                _ if voice.is_kept_for_its_light() => self.leaving_voices.push(voice),
                RecordingPhase::Finished(take) => self.place_voice_take(&take, voice),
                RecordingPhase::Failed(error) => self.report_voice_failure(&error, voice),
                RecordingPhase::Opening | RecordingPhase::Recording => {
                    self.leaving_voices.push(voice);
                }
            }
        }
    }

    /// Дубля нет. Если что-то успели сказать, человек узнаёт, сколько пропало и где лежит остальное.
    pub(super) fn report_voice_failure(&mut self, error: &EngineError, voice: VoiceRecording) {
        eprintln!("Запись голоса: {error}");
        self.voice_lost = voice.lost();
        self.voice_end = Some(VoiceRecordingEnd::Failed {
            refusal: match error {
                EngineError::MicrophoneLate => {
                    Refusal::new(RefusalCode::Unavailable).because(reasons::VOICE_TOO_LATE)
                }
                error => engine_failed(error),
            },
        });
        let (left, lost) = (voice.left(), voice.lost());
        self.tell_of_voice_trouble(match (error, left.first()) {
            (error, Some(file)) => {
                let folder = file.parent().unwrap_or(file);
                VoiceTrouble::cut_off(&notices::voice_error_text(error), folder, lost)
            }
            // Не записано ничего: диск не дал завести файл.
            (EngineError::Output { reason, .. }, None) => {
                VoiceTrouble::nothing_left(notices::no_place_for_voice(reason), lost)
            }
            (error, None) => VoiceTrouble::nothing_left(notices::voice_error_text(error), lost),
        });
        self.offer_what_is_left(&left);
        self.keep_for_its_light(voice);
    }

    /// О ней всё сказано, а система могла ещё и не отпустить устройства: знак горит, пока не отпустит.
    fn keep_for_its_light(&mut self, mut voice: VoiceRecording) {
        voice.is_told_about();
        if !voice.is_gone() {
            self.leaving_voices.push(voice);
        }
    }

    pub(super) fn place_voice_take(&mut self, take: &Take, mut voice: VoiceRecording) {
        self.find_a_place(take, &mut voice);
        self.keep_for_its_light(voice);
    }

    fn find_a_place(&mut self, take: &Take, voice: &mut VoiceRecording) {
        self.voice_lost = take.lost;
        self.take_turns.note(take, voice.turn());
        self.offer_what_is_left(&voice.left());
        if voice.project() != self.controller.project_turn() {
            return self.keep_aside(take, &take.parts, KeptAside::ProjectClosed);
        }
        let Ok(document) = self.controller.read_from(voice.seat()) else {
            return self.keep_aside(take, &take.parts, KeptAside::PlaceGone);
        };
        let places = voice.places(take, document.settings().frame_rate());
        if places.is_empty() {
            return self.keep_or_forget(take, voice);
        }
        // Право сверяют в миг результата: пока файл дописывался, его могли отобрать.
        if let Some(refusal) = self.lapse_of(voice) {
            return self.keep_aside(take, &take.parts, KeptAside::RightTaken(refusal));
        }
        let turns = &self.take_turns;
        let is_older = |file: &str| is_take(file) && !turns.is_newer(file, voice.turn());
        let newer = turns.others(&document, voice.turn()).newer;
        let mut ranges = places.iter().map(|(_, place)| place.timeline);
        let is_silent = ranges.clone().any(|own| document.sounds_over(own, &newer));
        let still_sounds = ranges.any(|own| document.keeps_voice_takes_sounding(own, is_older));
        let mut first = None;
        let mut last: Option<CommandOutcome> = None;
        for (index, (part, place)) in places.iter().enumerate() {
            let Some(done) = self.add_voice_part(voice, part, *place, last.as_ref()) else {
                let left: Vec<_> = places[index..]
                    .iter()
                    .map(|(part, _)| part.clone())
                    .collect();
                return self.keep_aside(take, &left, KeptAside::Refused);
            };
            // Отменит его человек и сохранит проект уже без него — следующий запуск о записи не спросит.
            self.controller.home().has_voices([part.path.clone()]);
            first = first.or_else(|| done.change().placed_clips().first().copied());
            last = Some(done);
        }
        self.voice_end = first.map(|clip| VoiceRecordingEnd::Placed {
            clip: ObjectId::Clip(clip.value()),
            interrupted: take.interrupted.as_ref().map(engine_failed),
        });
        let what = notices::voice_recorded(&names_of(&take.parts), take.interrupted.as_ref());
        let mut said = what.clone() + &notices::voice_lost(take.lost);
        if let Some(rescued) = take.parts.iter().find(|part| part.is_rescued) {
            said.push_str(&notices::voice_rescued(folder_of(rescued)));
        }
        if voice.has_stuttered() {
            said.push_str(notices::RECORDING_STUTTERED);
        }
        if is_silent {
            said.push_str(notices::NEWER_TAKE_SOUNDS);
        }
        if still_sounds {
            said.push_str(notices::OLDER_TAKE_SOUNDS);
        }
        if take.lost.is_none() && take.interrupted.is_none() {
            self.state.notify(said);
        } else {
            // Сам дубль на месте, а договорённого в нём нет.
            self.tell_of_voice_trouble(VoiceTrouble {
                lost: take.lost,
                what,
                whole: said,
            });
        }
    }

    /// Ставит один файл дубля. Следующие дописываются к той же правке, и отменяются они вместе. Пока файл дописывался, могли выбрать другое: тогда дубль встаёт молча.
    fn add_voice_part(
        &mut self,
        voice: &VoiceRecording,
        part: &TakePart,
        place: TakePlace,
        before: Option<&CommandOutcome>,
    ) -> Option<CommandOutcome> {
        let seat = voice.seat();
        // Прежние дубли считают заново: первый файл этого же дубля к ним уже относится, и второй обязан лечь на ту же дорожку.
        let document = self.controller.read_from(seat).ok()?;
        let source = MediaSourceSpec::new(
            &name_of(&part.path),
            MediaStreams::only(MediaKind::Audio),
            to_project_time(part.length),
        );
        let command = EditorCommand::AddVoiceTake {
            source: source.with_path(&part.path.to_string_lossy()),
            place,
            takes: self.take_turns.others(&document, voice.turn()),
        };
        self.answering(voice.asked(), |app| match before {
            None => app.carry_out_at(seat, command),
            Some(before) => app.complete_command(before.revision(), seat, command),
        })
    }

    /// После отсчёта ничего не записано. Остановил сам человек — файл не нужен. Оборвала беда — его не трогают: на отсчёте могли успеть сказать и важное.
    fn keep_or_forget(&mut self, take: &Take, voice: &mut VoiceRecording) {
        if let Some(trouble) = &take.interrupted {
            self.voice_end = Some(VoiceRecordingEnd::Failed {
                refusal: engine_failed(trouble),
            });
            let why = notices::voice_error_text(trouble);
            return self.tell_where_it_is(take, &take.parts, &why);
        }
        if voice.has_speech() {
            return self.keep_aside(take, &take.parts, KeptAside::ShorterThanFrame);
        }
        if voice.has_countdown_to_keep() {
            return say(format_args!(
                "The voice recording is kept in {}",
                paths_of(&take.parts)
            ));
        }
        // Файл уберут в стороне: диск бывает медленным.
        voice.abandon();
        self.voice_end = Some(VoiceRecordingEnd::NothingSaid);
        self.state.notify(notices::NOTHING_RECORDED);
    }

    fn keep_aside(&mut self, take: &Take, parts: &[TakePart], why: KeptAside) {
        let not_placed =
            || Refusal::new(RefusalCode::NotAllowedHere).because(reasons::VOICE_NOT_PLACED);
        let refusal = match &why {
            KeptAside::RightTaken(refusal) => refusal.clone(),
            KeptAside::ProjectClosed
            | KeptAside::PlaceGone
            | KeptAside::Refused
            | KeptAside::ShorterThanFrame => not_placed(),
        };
        self.voice_end = Some(VoiceRecordingEnd::Failed { refusal });
        let said = match why {
            KeptAside::RightTaken(_) => notices::RECORDING_RIGHT_TAKEN.to_owned(),
            KeptAside::ProjectClosed => notices::VOICE_PROJECT_CLOSED.to_owned(),
            KeptAside::PlaceGone => notices::VOICE_PLACE_GONE.to_owned(),
            KeptAside::ShorterThanFrame => notices::VOICE_TOO_SHORT.to_owned(),
            KeptAside::Refused => self.state.last_notice.clone().unwrap_or_default(),
        };
        self.tell_where_it_is(take, parts, &said);
    }

    /// Дубль остался файлами `parts`. Чего нет и в них, о том говорят здесь же, почему бы он ни остался.
    fn tell_where_it_is(&mut self, take: &Take, parts: &[TakePart], why: &str) {
        let folder = parts.first().map_or(Path::new(""), folder_of);
        let names = names_of(parts);
        self.tell_of_voice_trouble(VoiceTrouble::kept_aside(&names, folder, why, take.lost));
    }
}

fn folder_of(part: &TakePart) -> &Path {
    part.path.parent().unwrap_or(&part.path)
}

fn names_of(parts: &[TakePart]) -> String {
    let names: Vec<_> = parts.iter().map(|part| name_of(&part.path)).collect();
    names.join(" and ")
}

fn paths_of(parts: &[TakePart]) -> String {
    let paths: Vec<_> = parts
        .iter()
        .map(|part| part.path.display().to_string())
        .collect();
    paths.join(", ")
}

fn name_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or(path.as_os_str());
    stem.to_string_lossy().into_owned()
}
