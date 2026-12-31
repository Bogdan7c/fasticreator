//! Где фразы файла оказываются на монтаже после обычных правок.
use super::*;
use crate::automation::Hearing;
use crate::model::ids::TrackId;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{
    ClipEdge, ClipSpec, GapPolicy, LinkPolicy, Project, Speed, TrackState,
};
use crate::model::settings::ProjectSettings;
use crate::model::sound_care::RoleChoice;
use crate::model::sound_mix::Volume;
use crate::model::time::TimeRange;
use crate::test_support::DirectEdits;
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

    /// Кладёт чужую запись, в которой молчат.
    fn put_other(&mut self, start: f64, length: f64) -> ClipId {
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec = MediaSourceSpec::new("other.wav", streams, seconds(60.0));
        let other = spec.with_path("/media/other.wav");
        let other = self.project.add_source(other).unwrap();
        let voice = std::mem::replace(&mut self.voice, other);
        let clip = self.put(start, length, 0.0);
        self.voice = voice;
        clip
    }

    fn ask<T>(&self, offline: &[MediaId], ask: impl FnOnce(&SpokenMontage<'_>) -> T) -> T {
        let plan = PlaybackPlan::snapshot(&self.project).unwrap();
        let automation = SoundAutomation::of(&plan, &Hearing::default());
        let offline = offline.iter().copied().collect();
        ask(&SpokenMontage::new(
            &plan,
            &automation,
            &offline,
            self.project.speech_fixes(),
        ))
    }

    fn said(&self, spoken: &[Spoken]) -> Vec<TranscriptLine> {
        let transcripts = Transcripts::from_iter([(VOICE.into(), spoken.to_vec())]);
        self.ask(&[], |montage| montage.text(&transcripts).lines)
    }

    /// Фразы и секунды, на которых они звучат.
    fn lines(&self) -> Vec<(String, f64, f64)> {
        let phrases = [("раз", 10.0), ("два", 20.0), ("три", 30.0)];
        let spoken = phrases.map(|(text, start)| spoken(text, start, 4.0));
        let transcripts = Transcripts::from_iter([(VOICE.into(), spoken.to_vec())]);
        let lines = self.ask(&[], |montage| montage.text(&transcripts).lines);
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

/// Вырезанные слова остаются в своей фразе, стоят на шве и помнят, как их вернуть.
#[test]
fn cut_words_stay_in_their_phrase() {
    let mut studio = Studio::new();
    let first = studio.put(0.0, 2.0, 10.0);
    studio.put(2.0, 1.0, 13.0);
    let lines = studio.said(&[spoken("раз два, три четыре", 10.0, 4.0)]);
    let [line] = &lines[..] else {
        panic!("фраза распалась: {lines:?}");
    };
    assert_eq!(line.text, "раз два, три четыре");
    assert_eq!((line.start, line.end), (seconds(0.0), seconds(3.0)));
    let cut = line.words[2].cut.unwrap();
    assert_eq!(cut.before, first);
    assert_eq!((cut.from, cut.to), (seconds(0.0), seconds(1.0)));
    assert_eq!(line.words[2].start, seconds(2.0));
    let heard = line.heard().unwrap();
    assert_eq!(heard.text, "раз два, четыре");
    let last = heard.words.last().unwrap();
    assert_eq!(heard.text[last.text.clone()], *"четыре");
    assert_eq!((last.start, last.end), (seconds(2.0), seconds(3.0)));
}

#[test]
fn a_phrase_that_is_cut_out_whole_stands_on_the_seam() {
    let mut studio = Studio::new();
    studio.put(0.0, 5.0, 10.0);
    studio.put(5.0, 5.0, 30.0);
    let lines = studio.lines();
    let expected = [
        line("раз", 0.0, 4.0),
        line("два", 5.0, 5.0),
        line("три", 5.0, 9.0),
    ];
    assert_eq!(lines, expected);
    // Другой файл между кусками: это уже не вырезанное, а перестановка.
    let mut studio = Studio::new();
    studio.put(0.0, 5.0, 10.0);
    studio.put(6.0, 5.0, 30.0);
    assert_eq!(studio.lines().len(), 2);
}

/// Внутри составного клипа вырезанное видно только там, а разрезанный составной показывает своё.
#[test]
fn a_cut_compound_clip_shows_its_own_cut_words() {
    let mut studio = Studio::new();
    let whole = studio.put(0.0, 10.0, 10.0);
    let links = LinkPolicy::PreserveLinks;
    let folded = studio.project.fold_into_compound(&[whole], links).unwrap();
    let words = [spoken("раз два три четыре", 10.0, 4.0)];
    let range = TimeRange::new(seconds(1.0), seconds(2.0)).unwrap();
    studio
        .project
        .remove_range(range, GapPolicy::Close, &[])
        .unwrap();
    let lines = studio.said(&words);
    assert_eq!(lines.len(), 1);
    let cut: Vec<_> = lines[0]
        .words
        .iter()
        .map(|word| word.cut.is_some())
        .collect();
    assert_eq!(cut, [false, true, false, false]);
    assert_eq!(lines[0].words[1].cut.unwrap().before, folded.clips[0]);
}

/// Исправленное слово остаётся исправленным, даже если другая модель услышала здесь иное.
#[test]
fn a_fix_belongs_to_the_moment_in_the_file() {
    let mut studio = Studio::new();
    studio.put(0.0, 10.0, 10.0);
    let fix = SpeechFix::new(seconds(11.0), seconds(12.0), "Анна Петрова,").unwrap();
    studio
        .project
        .fix_speech(
            studio.voice,
            fix,
            TimeRange::new(Time::ZERO, seconds(1.0)).unwrap(),
        )
        .unwrap();
    for (heard, fixed) in [
        ("раз аня, три четыре", "раз Анна Петрова, три четыре"),
        (
            "один ан ня три пять семь восемь шесть",
            "один ан Анна Петрова, пять семь восемь шесть",
        ),
    ] {
        let lines = studio.said(&[spoken(heard, 10.0, 4.0)]);
        assert_eq!(lines[0].text, fixed);
        for word in &lines[0].words {
            let word = &fixed[word.text.clone()];
            assert!(!word.is_empty() && !word.contains(' '), "{word:?}");
        }
        let words = lines[0].words.windows(2);
        assert!(words.into_iter().all(|pair| pair[0].start <= pair[1].start));
    }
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

/// Запинки едут вместе с клипом, а вырезанные исчезают.
#[test]
fn hums_follow_their_clip() {
    let mut studio = Studio::new();
    studio.put(0.0, 40.0, 5.0);
    let hum = |start, end| {
        let at = |seconds| MediaTime::from_secs_f64(seconds);
        MediaRange::new(at(start), at(end))
    };
    let phrase = Spoken {
        hums: Some(vec![hum(14.5, 15.0), hum(17.0, 18.0)]),
        ..spoken("раз", 10.0, 4.0)
    };
    let hums = |studio: &Studio| -> Vec<(f64, f64)> {
        let lines = studio.said(std::slice::from_ref(&phrase));
        let hums = lines[0].hums.iter();
        hums.map(|hum| (hum.start().as_secs_f64(), hum.end().as_secs_f64()))
            .collect()
    };
    assert_eq!(hums(&studio), [(9.5, 10.0), (12.0, 13.0)]);
    let cut = TimeRange::new(seconds(9.0), seconds(11.0)).unwrap();
    let cut = studio.project.remove_range(cut, GapPolicy::Close, &[]);
    cut.unwrap();
    assert_eq!(hums(&studio), [(10.0, 11.0)]);
}

/// Вырезанное не рвёт кусок, а чужой материал посередине рвёт.
#[test]
fn a_run_survives_cuts_but_not_strangers() {
    let phrases = [("раз", 10.0), ("два", 20.0), ("три", 30.0)];
    let phrases = phrases.map(|(text, start)| spoken(text, start, 4.0));
    let mut studio = Studio::new();
    let clip = studio.put(0.0, 60.0, 0.0);
    let cut = TimeRange::new(seconds(15.0), seconds(19.0)).unwrap();
    let cut = studio.project.remove_range(cut, GapPolicy::Close, &[]);
    cut.unwrap();
    let transcripts = Transcripts::from_iter([(VOICE.into(), phrases.to_vec())]);
    let text = studio.ask(&[], |montage| montage.text(&transcripts));
    assert!(text.lines.iter().all(|line| line.run == text.lines[0].run));
    let missing = CutPlace {
        before: clip,
        from: Time::ZERO,
        to: seconds(4.0),
    };
    let at = seconds(15.0);
    assert_eq!(text.seams, [Seam { at, missing }]);

    let mut studio = Studio::new();
    studio.put(0.0, 16.0, 0.0);
    studio.put_other(16.0, 5.0);
    studio.put(21.0, 10.0, 16.0);
    let text = studio.ask(&[], |montage| montage.text(&transcripts));
    let [one, two] = &text.lines[..] else {
        panic!("{:?}", text.lines);
    };
    assert_ne!(one.run, two.run);
    assert_eq!(text.seams, []);
}

/// Составной клип с перебивкой внутри остаётся двумя кусками, и показанный дважды — тоже.
#[test]
fn a_compound_keeps_its_runs_apart() {
    let phrases = [("раз", 10.0), ("два", 20.0)].map(|(text, start)| spoken(text, start, 4.0));
    let transcripts = Transcripts::from_iter([(VOICE.into(), phrases.to_vec())]);
    let mut studio = Studio::new();
    let clips = [
        studio.put(0.0, 16.0, 0.0),
        studio.put_other(16.0, 5.0),
        studio.put(21.0, 10.0, 16.0),
    ];
    let links = LinkPolicy::PreserveLinks;
    studio.project.fold_into_compound(&clips, links).unwrap();
    let text = studio.ask(&[], |montage| montage.text(&transcripts));
    assert_eq!(text.lines.len(), 2);
    assert_ne!(text.lines[0].run, text.lines[1].run);
}

/// По примете решают, не пора ли слушать снова. От того, что тексту безразлично, она не меняется, иначе каждый сдвиг будил бы службу.
#[test]
fn the_print_notices_only_what_speech_depends_on() {
    let mut studio = Studio::new();
    let clip = studio.put(0.0, 10.0, 8.0);
    let titles = studio.project.add_track(TrackKind::Text, "T1");
    let before = speech_print(&studio.project);
    let track = studio.track;
    let project = &mut studio.project;
    project.move_clip(clip, track, seconds(5.0)).unwrap();
    let quieter = TrackState::Volume(Volume::from_db(-6.0));
    project.set_track_state(track, quieter).unwrap();
    project
        .set_track_state(track, TrackState::Solo(true))
        .unwrap();
    let range = TimeRange::new(seconds(0.0), seconds(2.0)).unwrap();
    let title = ClipSpec::text("Гость", "Гость", range);
    project.add_clip(titles, title).unwrap();
    assert_eq!(speech_print(project), before);
}

/// Каждая правка, после которой слушать нужно другое, меняет примету. Каждую пробуют на прежнем монтаже отдельно: вместе они прикрыли бы забытую.
#[test]
fn the_print_notices_everything_speech_depends_on() {
    type Edit = fn(&mut Studio, ClipId);
    let edits: [(&str, Edit); 7] = [
        ("заглушили", |studio, _| {
            let muted = TrackState::Muted(true);
            studio.project.set_track_state(studio.track, muted).unwrap();
        }),
        ("назвали музыкой", |studio, _| {
            let role = TrackState::Role(RoleChoice::Chosen(SoundRole::Music));
            studio.project.set_track_state(studio.track, role).unwrap();
        }),
        ("подрезали", |studio, clip| {
            let edge = ClipEdge::End;
            studio.project.trim_clip(clip, edge, seconds(4.0)).unwrap();
        }),
        ("выключили", |studio, clip| {
            let alone = LinkPolicy::IgnoreLinks;
            studio
                .project
                .set_clips_enabled(&[clip], false, alone)
                .unwrap();
        }),
        ("положили ещё", |studio, _| {
            studio.put(20.0, 5.0, 30.0);
        }),
        ("добавили файл", |studio, _| {
            studio.put_other(20.0, 5.0);
        }),
        ("убрали", |studio, _| {
            let all = TimeRange::new(seconds(0.0), seconds(10.0)).unwrap();
            let known = Default::default();
            let project = &mut studio.project;
            project
                .remove_ranges(&[all], GapPolicy::Keep, &[], &known)
                .unwrap();
        }),
    ];
    for (what, edit) in edits {
        let mut studio = Studio::new();
        let clip = studio.put(0.0, 10.0, 8.0);
        let before = speech_print(&studio.project);
        edit(&mut studio, clip);
        assert_ne!(speech_print(&studio.project), before, "{what}");
    }
}
