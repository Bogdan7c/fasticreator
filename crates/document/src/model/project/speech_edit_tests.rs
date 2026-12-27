//! Вырезать слова и вернуть их: монтаж после возврата тот же, что был.
use super::*;
use crate::model::{
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{
        Caption, CaptionDress, ClipSpec, GapPolicy, MediaPlace, NewTrackPlace, Speed, Track,
        TrackKind, TrackState,
    },
    text::{SubtitleOrigin, TextPresentation, WordTime, WordTimes, words_of},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

struct Film {
    project: Project,
    video: ClipId,
    music: TrackId,
}

/// Рассказ на камеру с нуля до двадцатой секунды и музыка под ним.
fn film() -> Film {
    let mut project = Project::new(Default::default());
    let both = MediaStreams {
        video: true,
        audio: true,
    };
    let talk = MediaSourceSpec::new("talk.mp4", both, seconds(60.0)).with_path("/tmp/talk.mp4");
    let talk = project.add_source(talk).unwrap();
    let clip = ClipSpec::media("talk", talk, range(0.0, 20.0), seconds(5.0), Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let video = project.insert_media(clip, place).unwrap().main.clip;
    let sound = MediaStreams::only(MediaKind::Audio);
    let song = MediaSourceSpec::new("song.mp3", sound, seconds(60.0)).with_path("/tmp/song.mp3");
    let song = project.add_source(song).unwrap();
    let music = project.add_track(TrackKind::Audio, "Music");
    let whole = range(0.0, 20.0);
    let spec = ClipSpec::media_stream(
        "song",
        song,
        MediaKind::Audio,
        whole,
        Time::ZERO,
        Speed::NORMAL,
    );
    project.add_clip(music, spec).unwrap();
    Film {
        project,
        video,
        music,
    }
}

impl Film {
    fn cut(&mut self, start: f64, end: f64) {
        let spared = [self.music];
        let range = range(start, end);
        self.project
            .remove_range(range, GapPolicy::Close, &spared, &Knowledge::default())
            .unwrap();
    }

    fn restore(&mut self, from: f64, to: f64) -> Result<EditOutcome, ClipOpError> {
        let place = CutPlace {
            before: self.video,
            from: seconds(from),
            to: seconds(to),
        };
        self.project
            .restore_cut(place, &[self.music], &Knowledge::default())
    }

    /// Начало, конец и первая секунда материала каждого клипа дорожки.
    fn spans(&self, track: usize) -> Vec<(f64, f64, f64)> {
        let clips = self.project.tracks()[track].clips().iter();
        clips
            .map(|clip| [clip.start(), clip.end(), clip.source_start()].map(Time::as_secs_f64))
            .map(Into::into)
            .collect()
    }

    fn track(&self, kind: TrackKind) -> usize {
        let mut tracks = self.project.tracks().iter();
        tracks
            .position(|track| track.kind() == kind && track.id() != self.music)
            .unwrap()
    }

    /// Картинка и звук рассказа стоят одинаково и связаны попарно.
    fn assert_talk(&self, expected: &[(f64, f64, f64)]) {
        let (video, audio) = (self.track(TrackKind::Video), self.track(TrackKind::Audio));
        assert_eq!(self.spans(video), expected, "картинка");
        assert_eq!(self.spans(audio), expected, "звук");
        let tracks = self.project.tracks();
        let pairs = tracks[video].clips().iter().zip(tracks[audio].clips());
        for (picture, sound) in pairs {
            assert_eq!(self.project.linked_partners(picture.id()), [sound.id()]);
        }
        let music = self.project.track(self.music).unwrap().clips();
        assert_eq!(music.len(), 1, "музыка цела");
        assert_eq!(music[0].timeline(), range(0.0, 20.0));
    }
}

#[test]
fn restored_words_leave_no_trace_of_the_cut() {
    let mut film = film();
    let before = film.project.clone();
    film.cut(4.0, 7.0);
    film.assert_talk(&[(0.0, 4.0, 5.0), (4.0, 17.0, 12.0)]);
    assert_eq!(film.restore(0.0, 3.0), Ok(EditOutcome::Changed));
    film.assert_talk(&[(0.0, 20.0, 5.0)]);
    assert_eq!(film.project.tracks(), before.tracks());
    // Второй раз возвращать нечего.
    assert_eq!(film.restore(0.0, 3.0), Err(ClipOpError::NothingCutHere));
}

#[test]
fn a_part_of_the_cut_returns_to_its_own_side() {
    // Начало вырезанного продолжает левый кусок.
    let mut film = film();
    film.cut(4.0, 7.0);
    film.restore(0.0, 1.0).unwrap();
    film.assert_talk(&[(0.0, 5.0, 5.0), (5.0, 18.0, 12.0)]);

    // Конец вырезанного срастается с правым.
    let mut film = self::film();
    film.cut(4.0, 7.0);
    film.restore(2.0, 3.0).unwrap();
    film.assert_talk(&[(0.0, 4.0, 5.0), (4.0, 18.0, 11.0)]);

    // Середина встаёт отдельным куском, и вокруг неё по-прежнему вырезано.
    let mut film = self::film();
    film.cut(4.0, 7.0);
    film.restore(1.0, 2.0).unwrap();
    film.assert_talk(&[(0.0, 4.0, 5.0), (4.0, 5.0, 10.0), (5.0, 18.0, 12.0)]);
    film.restore(0.0, 1.0).unwrap();
    film.assert_talk(&[(0.0, 6.0, 5.0), (6.0, 19.0, 12.0)]);
}

#[test]
fn a_faster_clip_returns_its_words_at_its_own_speed() {
    let mut film = film();
    let double = Speed::from_multiplier(2.0).unwrap();
    for clip in film
        .project
        .with_partners(&[film.video], LinkPolicy::PreserveLinks)
    {
        film.project.set_clip_speed(clip, double.into()).unwrap();
    }
    film.assert_talk(&[(0.0, 10.0, 5.0)]);
    film.cut(2.0, 3.0);
    film.assert_talk(&[(0.0, 2.0, 5.0), (2.0, 9.0, 11.0)]);
    film.restore(0.0, 1.0).unwrap();
    film.assert_talk(&[(0.0, 10.0, 5.0)]);
}

#[test]
fn music_is_cut_too_when_nobody_spares_it() {
    let mut film = film();
    film.project
        .remove_range(
            range(4.0, 7.0),
            GapPolicy::Close,
            &[],
            &Knowledge::default(),
        )
        .unwrap();
    let music = film.project.track(film.music).unwrap().clips();
    assert_eq!(music.len(), 2);
    assert_eq!(music[1].end(), seconds(17.0));
}

/// Звук видео на дорожке, названной музыкой, уехал бы от своей картинки.
#[test]
fn a_track_linked_to_the_picture_is_not_spared() {
    let mut film = film();
    let sound = film.track(TrackKind::Audio);
    let sound = film.project.tracks()[sound].id();
    let spared = [film.music, sound];
    film.project
        .remove_range(
            range(4.0, 7.0),
            GapPolicy::Close,
            &spared,
            &Knowledge::default(),
        )
        .unwrap();
    film.assert_talk(&[(0.0, 4.0, 5.0), (4.0, 17.0, 12.0)]);
}

#[test]
fn a_locked_sound_refuses_to_part_with_its_picture() {
    let mut film = film();
    film.cut(4.0, 7.0);
    let sound = film.track(TrackKind::Audio);
    let sound = film.project.tracks()[sound].id();
    let lock = TrackState::Lock(true);
    film.project.set_track_state(sound, lock).unwrap();
    assert_eq!(film.restore(0.0, 3.0), Err(ClipOpError::LinkedTrackLocked));
}

#[test]
fn different_files_and_reversed_clips_hide_no_cut() {
    let mut film = film();
    film.cut(4.0, 7.0);
    let right = film.project.next_clip(film.video).unwrap().id();
    assert_eq!(film.project.cut_after(film.video), Some(seconds(3.0)));
    film.project
        .set_clips_reversed(&[right], true, LinkPolicy::PreserveLinks)
        .unwrap();
    assert_eq!(film.project.cut_after(film.video), None);
}

/// Субтитр, слова которого идут по секунде.
fn caption(text: &str, start: f64) -> Caption {
    let ranges: Vec<_> = words_of(text).collect();
    let words = ranges.iter().enumerate().map(|(index, word)| WordTime {
        text: word.clone(),
        start: seconds(index as f64),
        end: seconds(index as f64 + 1.0),
    });
    let words = WordTimes::restore(words.collect(), text).unwrap();
    Caption {
        text: text.to_owned(),
        timeline: range(start, start + ranges.len() as f64),
        words,
    }
}

#[test]
fn captions_lose_only_the_words_that_were_cut() {
    let mut film = film();
    let dress = CaptionDress {
        text: TextPresentation::subtitle(SubtitleOrigin::Automatic),
        place: Default::default(),
        motions: Default::default(),
    };
    let all = ["раз два три", "четыре пять", "шесть семь", "восемь"];
    let starts = [0.0, 3.0, 5.0, 9.0];
    let captions = all.iter().zip(starts).map(|(text, at)| caption(text, at));
    film.project
        .place_captions(captions.collect(), &dress, &Knowledge::default())
        .unwrap();
    // Уходят «три», «четыре пять» целиком и «шесть».
    film.cut(2.0, 6.0);
    let shown = |film: &Film| -> Vec<(String, f64, f64)> {
        let clips = film.project.captions();
        clips
            .map(|clip| {
                let ClipContent::Text { text } = clip.content() else {
                    panic!("субтитр без текста");
                };
                (
                    text.clone(),
                    clip.start().as_secs_f64(),
                    clip.end().as_secs_f64(),
                )
            })
            .collect()
    };
    let left = [
        ("раз два".to_owned(), 0.0, 2.0),
        ("семь".to_owned(), 2.0, 3.0),
        ("восемь".to_owned(), 5.0, 6.0),
    ];
    assert_eq!(shown(&film), left);

    // Вырезанное посередине не делит субтитр, а слова остаются на своём звуке.
    let mut film = self::film();
    film.project
        .place_captions(
            vec![caption("раз два три", 0.0)],
            &dress,
            &Knowledge::default(),
        )
        .unwrap();
    film.cut(1.0, 2.0);
    assert_eq!(shown(&film), [("раз три".to_owned(), 0.0, 2.0)]);
    let clip = film.project.captions().next().unwrap();
    let words = clip.text_presentation().unwrap().words().as_slice();
    let starts: Vec<_> = words.iter().map(|word| word.start.as_secs_f64()).collect();
    assert_eq!(starts, [0.0, 1.0]);
}

/// Вторая камера вырезана так же, но её звук кончается раньше: вернуть её одну без него нельзя.
#[test]
fn a_pair_returns_whole_or_stays_as_it_is() {
    let mut film = film();
    let talk = film.project.media_sources()[0].id();
    let second = ClipSpec::media("two", talk, range(0.0, 20.0), seconds(30.0), Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let camera = film.project.insert_media(second, place).unwrap();
    let sound = camera.sound.unwrap().clip;
    film.cut(4.0, 6.0);
    film.project
        .trim_clip(sound, ClipEdge::End, seconds(3.0))
        .unwrap();
    let place = CutPlace {
        before: film.video,
        from: Time::ZERO,
        to: seconds(2.0),
    };
    film.project
        .restore_cut(place, &[film.music], &Knowledge::default())
        .unwrap();
    let end = |clip: ClipId| film.project.clip(clip).unwrap().end();
    assert_eq!(end(film.video), seconds(20.0));
    assert_eq!(end(camera.main.clip), seconds(4.0));
    assert_eq!(end(sound), seconds(3.0));
}

/// Возвращённое склеивается только на своём месте: разрез дальше сделал сам пользователь.
#[test]
fn a_blade_cut_after_the_restored_words_stays() {
    let mut film = film();
    let links = LinkPolicy::PreserveLinks;
    let split = film
        .project
        .split_clips(&[film.video], seconds(12.0), links);
    split.unwrap();
    let before = film.project.tracks().to_vec();
    film.cut(4.0, 6.0);
    let place = CutPlace {
        before: film.video,
        from: Time::ZERO,
        to: seconds(2.0),
    };
    film.project
        .restore_cut(place, &[film.music], &Knowledge::default())
        .unwrap();
    let spans = |tracks: &[Track]| -> Vec<Vec<TimeRange>> {
        let track = |track: &Track| track.clips().iter().map(Clip::timeline).collect();
        tracks.iter().map(track).collect()
    };
    assert_eq!(spans(film.project.tracks()), spans(&before));
}
