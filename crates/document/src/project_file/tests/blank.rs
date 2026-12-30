//! Строение проекта: монтаж узнаётся, а слов человека в нём нет.
use super::knobs::project_with;
use crate::{
    model::{
        fixtures::FixtureId,
        knowledge::Knowledge,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, TableEdit, TrackKind},
        simulation::ParticlePreset,
        table::{TableFile, TableSpec},
        time::{Time, TimeRange},
    },
    project_file::{blank, decode},
    test_support::{fixture_project, sample_effect},
};
use serde_json::Value;
use sheets::read_cells;

fn count_of_clips(project: &Project) -> usize {
    let tracks = project.tracks().iter();
    tracks.map(|track| track.clips().len()).sum()
}

#[test]
fn a_blank_of_every_fixture_opens_with_the_same_montage() {
    for id in FixtureId::ALL {
        let project = fixture_project(id);
        let text = blank(&project).unwrap().text;
        let read = decode(&text).unwrap_or_else(|error| panic!("{}: {error:?}", id.token()));
        assert_eq!(count_of_clips(&read), count_of_clips(&project));
        assert_eq!(read.media_sources().len(), project.media_sources().len());
        assert_eq!(read.settings(), project.settings());
        let text = String::from_utf8(text).unwrap();
        for source in project.media_sources().iter() {
            assert!(!text.contains(source.name()), "{}", id.token());
        }
    }
}

/// В каждом месте, куда человек может написать слово, стоит узнаваемое. В строении нет ни одного.
#[test]
fn no_word_of_the_person_is_left() {
    let (mut project, ..) = project_with(sample_effect());
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let path = "/home/zebra/zebra.mov";
    let spec = MediaSourceSpec::new("Zebra wedding.mov", streams, seconds(20.0));
    project.add_source(spec.with_path(path)).unwrap();
    let track = project.add_track(TrackKind::Text, "Zebra track");
    let title = ClipSpec::text("Zebra clip", "Дорогая zebra,\nпривет", range);
    project.add_clip(track, title).unwrap();
    let preset = &ParticlePreset::all()[0];
    let frame = project.settings().frame_size();
    let snow = ClipSpec::simulation("Zebra snow", preset.simulation(frame), range);
    let track = project.add_track(TrackKind::Text, "Zebra track 2");
    project.add_clip(track, snow).unwrap();
    let table = TableSpec {
        name: "Zebras".to_owned(),
        sheet: read_cells("Zebra\tAzebr\nZebra Kyiv\t100").unwrap().sheet,
        file: Some(TableFile {
            path: "/data/zebra.csv".to_owned(),
            is_followed: true,
        }),
        ..TableSpec::default()
    };
    let knowledge = Knowledge::default();
    project
        .edit_table(TableEdit::Add(table), &knowledge)
        .unwrap();

    let blanked = blank(&project).unwrap();
    let text = String::from_utf8(blanked.text.clone()).unwrap();
    for word in [
        "ebra",
        "Дорогая",
        "привет",
        "home",
        "Kyiv",
        ".csv",
        "@fragment",
    ] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    let read = decode(&blanked.text).unwrap();
    assert_eq!(count_of_clips(&read), count_of_clips(&project));
    // Колонки с именами одной длины не слились.
    assert!(text.contains("column 1") && text.contains("column 2"));
    // Перенос строки остался: от него зависит, как титр ляжет в кадр.
    assert!(text.contains("\\n"));
    // Чужой эффект назван отпечатком, а не именем папки.
    let file: Value = serde_json::from_slice(&blanked.text).unwrap();
    let copy = &file["project"]["effects"][0];
    assert_eq!(
        copy["shaders"].as_object().unwrap().keys().next().unwrap(),
        "1"
    );
    // Семя частиц стоит со своим местом.
    let [seed] = &blanked.seeds[..] else {
        panic!("{:?}", blanked.seeds);
    };
    assert!(seed.place.starts_with("tracks."), "{seed:?}");
    assert!(seed.value.parse::<f64>().is_ok());
}
