//! Настоящие правки в ветке — и строки, которые о них прочтёт человек.
use super::*;
use crate::{
    app::{
        editing_tests::{Window, seconds},
        variant_comparer::compare,
    },
    editor::{CompoundEdit, EditorCommand},
    model::{
        clip_style::{ClipStyle, StyleEdit},
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        keyframe::StyleParameter,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        music::Bpm,
        project::{
            Caption, CaptionDress, ClipEdge, ClipSpec, GapPolicy, LinkPolicy, MediaPlace,
            MusicEdit, NewTrackPlace, Speed, TrackKind,
        },
        text::{SubtitleOrigin, TextPresentation},
        time::TimeRange,
    },
};
use protocol::CompareVariants;
use std::collections::HashSet;

const MAIN: VariantId = VariantId::MAIN;

/// Окно, где показана ветка: правки пойдут в неё.
struct Bench {
    window: Window,
    made: VariantId,
}

impl Bench {
    fn grown_from(mut window: Window) -> Self {
        let made = window.app().controller.make_variant("Helper").unwrap();
        window.app().controller.show_variant(made).unwrap();
        Self { window, made }
    }

    fn new() -> Self {
        Self::grown_from(Window::new())
    }

    fn edit(&mut self, command: EditorCommand) {
        self.window.app().controller.apply(command).unwrap();
    }

    fn edit_main(&mut self, command: EditorCommand) {
        let made = self.made;
        self.window.app().controller.show_variant(MAIN).unwrap();
        self.edit(command);
        self.window.app().controller.show_variant(made).unwrap();
    }

    fn read(&mut self) -> Comparison {
        let (session, link) = self.window.app().controller.line_for_reading();
        let pair = Pair {
            from: self.made,
            into: MAIN,
        };
        let comparison = compare(&session, link, pair).unwrap();
        // Что бы ни поменяли, каждая часть стоит под чьей-то галочкой: иначе её нельзя ни взять, ни оставить.
        let how = CompareVariants {
            with: Some(MAIN),
            with_at: None,
            only: vec![Side::Theirs, Side::Dispute],
        };
        let found = session.compare_variants(link, self.made, &how).unwrap();
        let rows = comparison.objects.iter().flat_map(|object| &object.rows);
        let rows = rows.flat_map(|row| row.units.iter().chain(&row.brings));
        let disputes = comparison.disputes.iter().flat_map(|own| &own.units);
        let shown: HashSet<_> = rows.chain(disputes).collect();
        let found: HashSet<_> = found.differences.iter().map(|own| &own.unit).collect();
        assert_eq!(shown, found);
        comparison
    }

    /// Имена объектов и слова их строк.
    fn told(&mut self) -> Vec<(String, Vec<String>)> {
        let objects = self.read().objects.into_iter();
        let told = objects.map(|object| {
            let rows = object.rows.into_iter();
            let rows = rows.map(|row| match row.title {
                Some(title) => format!("{title} {}", row.words),
                None => row.words,
            });
            (object.title, rows.collect())
        });
        told.collect()
    }
}

fn told(title: &str, rows: &[&str]) -> (String, Vec<String>) {
    let rows = rows.iter().map(|row| (*row).to_owned());
    (title.to_owned(), rows.collect())
}

fn style(clip: ClipId, parameter: StyleParameter, value: f64) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(parameter, value)],
    }
}

fn delete(clips: Vec<ClipId>) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips,
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    }
}

/// Проект, где два субтитра поставила речь.
fn with_captions() -> Window {
    let mut window = Window::new();
    let caption = |text: &str, from: f64| Caption {
        text: text.to_owned(),
        timeline: TimeRange::new(seconds(from), seconds(from + 1.0)).unwrap(),
        words: Default::default(),
    };
    let place = EditorCommand::PlaceCaptions {
        captions: vec![
            caption("Hello there", 1.0),
            caption("How are you", 3.0),
            caption("Good bye", 5.0),
        ],
        dress: Box::new(CaptionDress {
            text: TextPresentation::subtitle(SubtitleOrigin::Automatic),
            place: ClipStyle::default(),
            motions: Vec::new(),
        }),
    };
    window.app().controller.apply(place).unwrap();
    window
}

#[test]
fn a_clip_gathers_everything_done_to_it() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    bench.edit(style(clip, StyleParameter::Opacity, 40.0));
    bench.edit(EditorCommand::AddClipEffect {
        clip,
        kind: EffectKind::from(BuiltInEffect::GaussianBlur),
        placement: EffectPlacement::Last,
    });
    let rows = &["opacity 100% → 40%", "Gaussian blur added"];
    assert_eq!(bench.told(), [told("talk.mp4", rows)]);
    let comparison = bench.read();
    assert_eq!(comparison.count(), 2);
    assert_eq!(comparison.marks, HashMap::from([(clip, ClipMark::Changed)]));
    let spot = comparison.objects[0].spot.unwrap();
    assert_eq!((spot.clip, spot.at), (Some(clip), Time::ZERO));
}

#[test]
fn a_trim_is_one_row_however_many_parts_it_touched() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    bench.edit(EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::Start,
        at: seconds(1.5),
    });
    let comparison = bench.read();
    assert_eq!(bench.told(), [told("talk.mp4", &["starts 1.5 s later"])]);
    let units = &comparison.objects[0].rows[0].units;
    let parts: Vec<_> = units.iter().map(|unit| unit.part.as_deref()).collect();
    assert_eq!(parts, [Some("clock"), Some("place")]);
}

/// Файл, дорожка и клип появились одним движением: в списке это одна строка, и берут её целиком.
#[test]
fn a_new_clip_brings_its_track_and_file() {
    let mut bench = Bench::new();
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("logo.mp4", streams, seconds(9.0)).with_path("/tmp/logo.mp4");
    bench.edit(EditorCommand::AddMediaSource { spec });
    let media = bench.window.app().document().media_sources()[1].id();
    let range = TimeRange::new(seconds(3.0), seconds(5.0)).unwrap();
    bench.edit(EditorCommand::InsertMedia {
        spec: ClipSpec::media("logo.mp4", media, range, Time::ZERO, Speed::NORMAL),
        place: MediaPlace::NewTrack(NewTrackPlace::Bottom),
    });
    assert_eq!(bench.told(), [told("logo.mp4", &["added"])]);
    let comparison = bench.read();
    let row = &comparison.objects[0].rows[0];
    let brought: HashSet<_> = row.brings.iter().map(|unit| unit.object.kind()).collect();
    let expected = [protocol::ObjectKind::Track, protocol::ObjectKind::Media];
    assert_eq!(brought, HashSet::from(expected));
    // В принимающей ветке его ещё нет: щелчок ведёт к его мигу, а выделять нечего.
    let spot = row.spot.unwrap();
    assert_eq!((spot.clip, spot.at), (None, seconds(3.0)));
}

/// Файл положили в библиотеку, а на монтаж не поставили.
#[test]
fn a_new_file_alone_stands_by_itself() {
    let mut bench = Bench::new();
    let spec = MediaSourceSpec::new(
        "logo.mp4",
        MediaStreams::only(MediaKind::Video),
        seconds(9.0),
    );
    bench.edit(EditorCommand::AddMediaSource { spec });
    assert_eq!(bench.told(), [told("logo.mp4", &["added"])]);
}

#[test]
fn a_removed_clip_is_marked_where_it_still_stands() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    bench.edit(delete(vec![clip]));
    let comparison = bench.read();
    assert_eq!(comparison.marks.get(&clip), Some(&ClipMark::Removed));
    let titles: Vec<_> = comparison.objects.iter().map(|own| &own.title).collect();
    assert!(titles.contains(&&"talk.mp4".to_owned()), "{titles:?}");
    let spots = comparison.objects.iter().filter_map(|own| own.spot);
    assert!(spots.into_iter().any(|spot| spot.clip == Some(clip)));
}

#[test]
fn captions_of_one_track_are_one_group() {
    let mut bench = Bench::grown_from(with_captions());
    let captions: Vec<_> = {
        let clips = bench.window.clips(TrackKind::Text).into_iter();
        clips.map(Clip::id).collect()
    };
    let track = {
        let document = bench.window.app().document();
        let mut tracks = document.tracks().iter();
        tracks
            .find(|track| track.kind() == TrackKind::Text)
            .unwrap()
            .id()
    };
    for (clip, start) in [(captions[0], 1.5), (captions[1], 3.5)] {
        bench.edit(EditorCommand::MoveClip {
            clip,
            to_track: track,
            start: seconds(start),
        });
    }
    bench.edit(style(captions[1], StyleParameter::Opacity, 50.0));
    bench.edit(delete(vec![captions[2]]));
    let comparison = bench.read();
    let [group] = &comparison.objects[..] else {
        panic!("{:?}", bench.told());
    };
    assert_eq!(group.title, "Captions");
    assert_eq!(
        group.summary.as_deref(),
        Some("1 moved, 1 changed, 1 removed")
    );
    let rows = &[
        "“Hello there” 0.5 s later",
        "“How are you” 0.5 s later, opacity 100% → 50%",
        "“Good bye” removed",
    ];
    assert_eq!(bench.told(), [told("Captions", rows)]);
}

#[test]
fn markers_and_music_have_names_of_their_own() {
    let mut bench = Bench::new();
    bench.edit(EditorCommand::AddMarker { at: seconds(2.0) });
    let tempo = Bpm::new(96.0).unwrap();
    bench.edit(EditorCommand::EditMusic(MusicEdit::Tempo(tempo)));
    let expected = [
        told("Marker at 0:02", &["added"]),
        told("Project music", &["tempo 120 → 96 BPM"]),
    ];
    assert_eq!(bench.told(), expected);
}

/// Клип собрали в графику: её внутренность — не отдельные перемены.
#[test]
fn a_folded_clip_is_one_new_graphic() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    bench.edit(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![clip],
        links: LinkPolicy::PreserveLinks,
        center: None,
    }));
    let comparison = bench.read();
    // Картинка и звук графики стоят на таймлайне двумя клипами.
    let added = &["added"];
    let expected = [told("Compound 1", added), told("Compound 1 · sound", added)];
    assert_eq!(bench.told(), expected);
    let brought = |object: &ChangedObject| !object.rows[0].brings.is_empty();
    assert!(comparison.objects.iter().all(brought));
}

#[test]
fn a_dispute_tells_both_sides_and_where_it_is() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    bench.edit(style(clip, StyleParameter::Opacity, 40.0));
    bench.edit(style(clip, StyleParameter::Rotation, 15.0));
    bench.edit_main(style(clip, StyleParameter::Opacity, 70.0));
    let comparison = bench.read();
    let [dispute] = &comparison.disputes[..] else {
        panic!("{:?}", comparison.disputes);
    };
    assert_eq!(dispute.title, "talk.mp4");
    assert_eq!(dispute.was, "Opacity was 100% in the common version");
    assert_eq!(
        (dispute.mine.as_str(), dispute.theirs.as_str()),
        ("70%", "40%")
    );
    assert_eq!(dispute.spot.unwrap().clip, Some(clip));
    assert_eq!(comparison.marks[&clip], ClipMark::Disputed);
    assert_eq!(comparison.count(), 2);
}

/// Обе подвинули один клип: место и начало отсчёта ключей — один спор, а не два.
#[test]
fn a_disputed_move_is_one_question() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    let track = bench.window.app().document().tracks()[0].id();
    let moved = |start| EditorCommand::MoveClip {
        clip,
        to_track: track,
        start: seconds(start),
    };
    bench.edit(moved(1.0));
    bench.edit_main(moved(2.0));
    let comparison = bench.read();
    let mine = comparison
        .disputes
        .iter()
        .filter(|own| own.title == "talk.mp4");
    let told: Vec<_> = mine
        .map(|own| (own.mine.as_str(), own.theirs.as_str()))
        .collect();
    assert_eq!(told, [("2 s later", "1 s later")]);
}

#[test]
fn a_part_is_named_as_the_panel_calls_it() {
    let mut bench = Bench::new();
    let clip = bench.window.video(0);
    bench.edit(style(clip, StyleParameter::Opacity, 40.0));
    let comparison = bench.read();
    let document = bench.window.app().document();
    let unit = &comparison.objects[0].rows[0].units[0];
    let sides = [document, document];
    assert_eq!(
        names_of(std::slice::from_ref(unit), sides),
        ["talk.mp4 (opacity)"]
    );
    let whole = Unit {
        part: None,
        ..unit.clone()
    };
    let both = [unit.clone(), whole.clone(), whole];
    assert_eq!(
        names_of(&both, sides),
        ["talk.mp4"],
        "целиком — значит и эту часть"
    );
}
