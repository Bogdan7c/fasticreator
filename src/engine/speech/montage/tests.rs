//! Где фразы файла оказываются на монтаже после обычных правок.
use super::*;
use crate::engine::automation::Hearing;
use crate::model::ids::TrackId;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, LinkPolicy, Project, Speed, TrackState};
use crate::model::settings::ProjectSettings;
use crate::model::sound_care::RoleChoice;
use crate::model::time::TimeRange;
use media_engine::test_support::spoken;
use media_engine::time::MediaTime;

const VOICE: &str = "/media/voice.wav";

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Запись в 60 секунд, где говорят на 10-й, 20-й и 30-й, по четыре секунды.
struct Studio {
    project: Project,
    voice: MediaId,
    track: TrackId,
}

impl Studio {
    fn new() -> Self {
        let mut project = Project::new(ProjectSettings::default());
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec = MediaSourceSpec::new("voice.wav", streams, seconds(60.0)).with_path(VOICE);
        let voice = project.add_source(spec).unwrap();
        let track = project.add_track(TrackKind::Audio, "A1");
        let role = TrackState::Role(RoleChoice::Chosen(SoundRole::Voice));
        project.set_track_state(track, role).unwrap();
        Self {
            project,
            voice,
            track,
        }
    }

    /// Кладёт кусок записи, начиная с её секунды `from`.
    fn put(&mut self, start: f64, length: f64, from: f64) -> ClipId {
        let at = TimeRange::new(seconds(start), seconds(start + length)).unwrap();
        let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
        let spec = ClipSpec::media_stream("clip", self.voice, stream, at, seconds(from), speed);
        self.project.add_clip(self.track, spec).unwrap()
    }

    fn ask<T>(&self, offline: &[MediaId], ask: impl FnOnce(&SpokenMontage<'_>) -> T) -> T {
        let plan = PlaybackPlan::snapshot(&self.project).unwrap();
        let automation = SoundAutomation::of(&plan, &Hearing::default());
        let offline = offline.iter().copied().collect();
        ask(&SpokenMontage::new(&plan, &automation, &offline))
    }

    /// Фразы и секунды, на которых они звучат.
    fn lines(&self) -> Vec<(String, f64, f64)> {
        let phrases = [("раз", 10.0), ("два", 20.0), ("три", 30.0)];
        let spoken = phrases.map(|(text, start)| spoken(text, start, 4.0));
        let transcripts = Transcripts::from_iter([(VOICE.into(), spoken.to_vec())]);
        let lines = self.ask(&[], |montage| montage.lines(&transcripts));
        let round = |at: Time| (at.as_secs_f64() * 100.0).round() / 100.0;
        lines
            .into_iter()
            .map(|line| (line.text, round(line.start), round(line.end)))
            .collect()
    }

    /// Начало, конец и первое место каждого нужного отрезка.
    fn needs(&self, near: f64) -> Vec<(f64, f64, f64)> {
        let needs = self.ask(&[], |montage| montage.needs(seconds(near)));
        let ends =
            |need: SpeechNeed| [need.start, need.end, need.focus].map(MediaTime::as_secs_f64);
        needs.into_iter().map(|need| ends(need).into()).collect()
    }
}

fn line(text: &str, start: f64, end: f64) -> (String, f64, f64) {
    (text.to_owned(), start, end)
}

#[test]
fn phrases_follow_their_clips_and_cut_out_ones_disappear() {
    let mut studio = Studio::new();
    // Сначала третья фраза, потом первая; вторая вырезана.
    studio.put(0.0, 10.0, 28.0);
    studio.put(10.0, 10.0, 8.0);
    assert_eq!(
        studio.lines(),
        [line("три", 2.0, 6.0), line("раз", 12.0, 16.0)]
    );
}

/// Разрез посреди фразы не удваивает её: она остаётся там, где её середина.
#[test]
fn a_split_phrase_is_shown_once() {
    let mut studio = Studio::new();
    let clip = studio.put(0.0, 60.0, 0.0);
    studio.project.split_clip(clip, seconds(21.0)).unwrap();
    let lines = studio.lines();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1], line("два", 21.0, 24.0));
}

/// Из фразы, от которой в монтаже осталась часть, видны только слова, которые слышно.
#[test]
fn a_cut_phrase_keeps_the_words_that_are_heard() {
    let mut studio = Studio::new();
    studio.put(0.0, 2.0, 10.0);
    studio.put(2.0, 1.0, 13.0);
    let phrase = spoken("раз два, три четыре", 10.0, 4.0);
    let transcripts = Transcripts::from_iter([(VOICE.into(), vec![phrase])]);
    let lines = studio.ask(&[], |montage| montage.lines(&transcripts));
    let texts: Vec<_> = lines.iter().map(|line| &*line.text).collect();
    assert_eq!(texts, ["раз два,", "четыре"]);
    let word = &lines[0].words[1];
    assert_eq!(lines[0].text[word.text.clone()], *"два,");
    assert_eq!((word.start, word.end), (seconds(1.0), seconds(2.0)));
    assert_eq!(lines[1].text[lines[1].words[0].text.clone()], *"четыре");
    assert_eq!((lines[1].start, lines[1].end), (seconds(2.0), seconds(3.0)));
}

#[test]
fn a_faster_clip_brings_phrases_closer() {
    let mut studio = Studio::new();
    let clip = studio.put(0.0, 40.0, 0.0);
    let double = Speed::from_multiplier(2.0).unwrap();
    studio.project.set_clip_speed(clip, double.into()).unwrap();
    assert_eq!(studio.lines()[0], line("раз", 5.0, 7.0));
}

#[test]
fn a_compound_clip_speaks_wherever_it_stands() {
    let mut studio = Studio::new();
    studio.put(0.0, 10.0, 28.0);
    let second = studio.put(10.0, 10.0, 8.0);
    let expected = studio.lines();
    let needs = studio.needs(12.0);
    let links = LinkPolicy::PreserveLinks;
    studio.project.fold_into_compound(&[second], links).unwrap();
    assert_eq!(studio.lines(), expected);
    assert_eq!(studio.needs(12.0), needs);
}

#[test]
fn the_nearest_clip_is_asked_for_first() {
    let mut studio = Studio::new();
    studio.put(0.0, 10.0, 0.0);
    studio.put(20.0, 10.0, 40.0);
    assert_eq!(studio.needs(3.0), [(0.0, 10.0, 3.0), (40.0, 50.0, 40.0)]);
    assert_eq!(studio.needs(25.0), [(40.0, 50.0, 45.0), (0.0, 10.0, 10.0)]);
}

/// Слушается то, что услышит зритель: без музыки, заглушённого, выключенного и пропавшего.
#[test]
fn only_what_the_viewer_hears_spoken_is_asked_for() {
    let mut studio = Studio::new();
    let clip = studio.put(0.0, 10.0, 8.0);
    let is_empty = |studio: &Studio| studio.needs(0.0).is_empty() && studio.lines().is_empty();
    assert!(!is_empty(&studio));
    assert!(studio.ask(&[studio.voice], |montage| {
        montage.needs(Time::ZERO).is_empty()
    }));

    let role = |role| TrackState::Role(RoleChoice::Chosen(role));
    for (off, on) in [
        (TrackState::Muted(true), TrackState::Muted(false)),
        (role(SoundRole::Music), role(SoundRole::Effects)),
    ] {
        studio.project.set_track_state(studio.track, off).unwrap();
        assert!(is_empty(&studio), "{off:?}");
        let is_music = off == role(SoundRole::Music);
        assert_eq!(studio.ask(&[], |montage| montage.has_music()), is_music);
        studio.project.set_track_state(studio.track, on).unwrap();
        assert!(!is_empty(&studio), "{on:?}");
    }
    let links = LinkPolicy::PreserveLinks;
    studio
        .project
        .set_clips_enabled(&[clip], false, links)
        .unwrap();
    assert!(is_empty(&studio));
}

/// «Соло» соседней дорожки — временное прослушивание: текст от него не пропадает.
#[test]
fn soloing_another_track_keeps_the_text() {
    let mut studio = Studio::new();
    studio.put(0.0, 10.0, 8.0);
    assert!(!studio.ask(&[], |montage| montage.has_music()));
    let other = studio.project.add_track(TrackKind::Audio, "A2");
    studio
        .project
        .set_track_state(other, TrackState::Solo(true))
        .unwrap();
    assert_eq!(studio.lines().len(), 1);
}
