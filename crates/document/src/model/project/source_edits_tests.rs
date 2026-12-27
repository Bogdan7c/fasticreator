//! Четыре способа поставить материал: что сдвигается, что исчезает и что поверх чего.

use super::*;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use LinkPolicy::PreserveLinks;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Дорожка и её клипы: имя материала, начало, конец.
type Row<'a> = (TrackKind, Vec<(&'a str, f64, f64)>);

struct Library {
    project: Project,
    film: MediaId,
    insert: MediaId,
    song: MediaId,
}

/// Фильм со звуком уже стоит на [0, 10); вставка со звуком длится две секунды, песня — три.
fn library() -> Library {
    let mut project = Project::new(Default::default());
    let both = MediaStreams {
        video: true,
        audio: true,
    };
    let mut add = |name: &str, streams, length| {
        let spec = MediaSourceSpec::new(name, streams, seconds(length));
        project.add_source(spec).unwrap()
    };
    let film = add("film", both, 10.0);
    let insert = add("insert", both, 2.0);
    let song = add("song", MediaStreams::only(MediaKind::Audio), 3.0);
    let mut library = Library {
        project,
        film,
        insert,
        song,
    };
    library.place(film, SourceEdit::Append, 0.0);
    library
}

impl Library {
    fn place(&mut self, media: MediaId, edit: SourceEdit, at: f64) -> InsertedMedia {
        self.project
            .place_material(
                Material::Media(media),
                edit,
                seconds(at),
                PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap()
    }

    /// Дорожки сверху вниз: имя материала и его место.
    fn rows(&self) -> Vec<Row<'_>> {
        let clip = |clip: &'_ Clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64());
        self.project
            .tracks()
            .iter()
            .map(|track| {
                let clips = track.clips().iter();
                (
                    track.kind(),
                    clips
                        .map(|it| (it.name(), clip(it).0, clip(it).1))
                        .collect(),
                )
            })
            .collect()
    }
}

use TrackKind::{Audio, Text, Video};

#[test]
fn insert_splits_the_clip_and_pushes_picture_and_sound_together() {
    let mut library = library();
    library.place(library.insert, SourceEdit::Insert, 4.0);
    let row = vec![
        ("film", 0.0, 4.0),
        ("insert", 4.0, 6.0),
        ("film", 6.0, 12.0),
    ];
    assert_eq!(library.rows(), [(Video, row.clone()), (Audio, row)]);
}

#[test]
fn overwrite_keeps_the_length_and_replaces_what_was_there() {
    let mut library = library();
    library.place(library.insert, SourceEdit::Overwrite, 4.0);
    let row = vec![
        ("film", 0.0, 4.0),
        ("insert", 4.0, 6.0),
        ("film", 6.0, 10.0),
    ];
    assert_eq!(library.rows(), [(Video, row.clone()), (Audio, row)]);
    let rest = library.project.tracks()[0].clips()[2].source_start();
    assert_eq!(rest, seconds(6.0), "продолжение фильма уехало");
}

#[test]
fn append_goes_to_the_end_whatever_the_playhead_says() {
    let mut library = library();
    library.place(library.insert, SourceEdit::Append, 4.0);
    let row = vec![("film", 0.0, 10.0), ("insert", 10.0, 12.0)];
    assert_eq!(library.rows(), [(Video, row.clone()), (Audio, row)]);
}

#[test]
fn connected_material_lies_above_and_reuses_free_tracks() {
    let mut library = library();
    library.place(library.insert, SourceEdit::Connect, 1.0);
    library.place(library.insert, SourceEdit::Connect, 5.0);
    let film = vec![("film", 0.0, 10.0)];
    let above = vec![("insert", 1.0, 3.0), ("insert", 5.0, 7.0)];
    let expected = [
        (Video, above.clone()),
        (Video, film.clone()),
        (Audio, film),
        (Audio, above),
    ];
    assert_eq!(library.rows(), expected);
    // Занятое место наверху: третий клип ложится ещё выше, а не прячется.
    library.place(library.insert, SourceEdit::Connect, 2.0);
    assert_eq!(library.rows()[0], (Video, vec![("insert", 2.0, 4.0)]));
}

#[test]
fn titles_stay_above_every_picture() {
    let mut library = library();
    let title = |start| {
        let range = TimeRange::new(seconds(start), seconds(start + 2.0)).unwrap();
        ClipSpec::text("title", "Title", range)
    };
    library.project.connect_clip(title(0.0)).unwrap();
    library.project.connect_clip(title(5.0)).unwrap();
    library.place(library.insert, SourceEdit::Connect, 0.0);
    let rows = library.rows();
    let kinds: Vec<TrackKind> = rows.iter().map(|row| row.0).collect();
    assert_eq!(kinds, [Text, Video, Video, Audio, Audio]);
    assert_eq!(rows[0].1.len(), 2, "второй титр занял новую дорожку");
}

#[test]
fn sound_file_never_moves_the_picture() {
    for edit in [
        SourceEdit::Insert,
        SourceEdit::Overwrite,
        SourceEdit::Connect,
    ] {
        let mut library = library();
        library.place(library.song, edit, 4.0);
        let film = vec![("film", 0.0, 10.0)];
        let expected = [
            (Video, film.clone()),
            (Audio, film),
            (Audio, vec![("song", 4.0, 7.0)]),
        ];
        assert_eq!(library.rows(), expected, "{edit:?}");
    }
    let mut library = library();
    library.place(library.song, SourceEdit::Append, 4.0);
    let sound = vec![("film", 0.0, 10.0), ("song", 10.0, 13.0)];
    assert_eq!(library.rows()[1], (Audio, sound));
}

#[test]
fn locked_main_track_refuses_and_empty_project_starts_a_track() {
    let mut library = library();
    let main = library.project.main_track().unwrap();
    library
        .project
        .set_track_state(main, crate::model::project::TrackState::Lock(true))
        .unwrap();
    for edit in [
        SourceEdit::Insert,
        SourceEdit::Overwrite,
        SourceEdit::Append,
    ] {
        let refused = library.project.place_material(
            Material::Media(library.film),
            edit,
            seconds(4.0),
            PreserveLinks,
            &Knowledge::default(),
        );
        assert_eq!(refused, Err(ClipOpError::TrackLocked), "{edit:?}");
    }
    let mut empty = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let media = empty
        .add_source(MediaSourceSpec::new("clip", streams, seconds(2.0)))
        .unwrap();
    let placed = empty
        .place_material(
            Material::Media(media),
            SourceEdit::Insert,
            seconds(3.0),
            PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(empty.clip(placed.main.clip).unwrap().start(), seconds(3.0));
}

#[test]
fn appended_song_skips_a_locked_track_and_overlapped_ends() {
    let mut library = library();
    // Песня поверх длинного звука фильма: начинается позже, кончается раньше.
    let film_sound = library.project.tracks()[1].id();
    let range = TimeRange::new(seconds(2.0), seconds(5.0)).unwrap();
    let song = ClipSpec::media("song", library.song, range, Time::ZERO, Speed::NORMAL)
        .with_stream(MediaKind::Audio);
    library
        .project
        .insert_media(song, MediaPlace::Track(film_sound))
        .unwrap();
    library.place(library.song, SourceEdit::Append, 0.0);
    assert_eq!(library.rows()[1].1.last(), Some(&("song", 10.0, 13.0)));

    library.place(library.song, SourceEdit::Connect, 0.0);
    library
        .project
        .set_track_state(film_sound, crate::model::project::TrackState::Lock(true))
        .unwrap();
    library.place(library.song, SourceEdit::Append, 0.0);
    assert_eq!(
        library.rows()[2].1.len(),
        2,
        "песня не нашла свободную дорожку"
    );
}
