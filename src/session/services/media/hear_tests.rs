//! За что служба взялась бы сама: порядок, прокрученное мимо и цена круга.
use super::*;
use crate::{
    export::{ExportDesk, fake::FakeRunner},
    model::{
        media::{MediaSourceSpec, MediaStreams},
        time::TICKS_PER_SECOND,
    },
    session::services::media::fake::film_that_listens,
    session::works::{
        Chosen,
        attention::SoundsSought,
        fake::{NoCard, memory, settings, tools},
        tools::Memory,
    },
    test_support::DirectEdits as _,
};
use kernel::{Everywhere, ProjectTurn};
use protocol::Revision;
use std::time::{Duration, Instant};

/// Открытый проект и память, по которой служба отвечает.
struct Desk {
    open: Everywhere,
    memory: Memory,
    settings: Chosen,
}

impl Desk {
    fn of(document: Project) -> Self {
        let exports = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
        Self {
            open: Everywhere {
                project: ProjectTurn::FIRST,
                shown: VariantId::MAIN,
                documents: vec![Frozen {
                    document,
                    knowledge: Knowledge::default(),
                    variant: VariantId::MAIN,
                    revision: Revision(1),
                    project: ProjectTurn::FIRST,
                    untied: Default::default(),
                }],
                awaited: Vec::new(),
            },
            memory: memory(&tools(Arc::new(NoCard::default()), &exports)),
            settings: settings().now(),
        }
    }

    fn keys(&self, service: &Hear) -> Vec<String> {
        let now = Situation {
            open: &self.open,
            settings: &self.settings,
            memory: &self.memory,
        };
        let wanted = service.wanted(&now).into_iter();
        wanted.map(|own| own.key).collect()
    }

    fn shows(&self, waves: &[MediaContentKey]) {
        let sought = SoundsSought {
            waves: waves.to_vec(),
            ..Default::default()
        };
        self.memory.attention.seeks_sounds(&Arc::new(sought));
    }
}

/// Библиотека из стольких песен.
fn library(songs: usize) -> (Project, Vec<MediaContentKey>) {
    let mut project = Project::new(Default::default());
    let minute = Time::from_ticks(TICKS_PER_SECOND * 60);
    let mut add = |number: usize| {
        let streams = MediaStreams::only(crate::model::media::MediaKind::Audio);
        let path = format!("/nonexistent/song-{number}.wav");
        let spec = MediaSourceSpec::new(&path, streams, minute).with_path(&path);
        let media = project.add_source(spec).unwrap();
        project.media_source(media).unwrap().content_key()
    };
    let songs = (0..songs).map(&mut add).collect();
    (project, songs)
}

/// Звук, которого ждёт чья-то правка, идёт первым, за ним — движения, потом рисунки. Услышанного не называют.
#[test]
fn an_edit_that_waits_comes_first() {
    let service = Hear::default();
    let mut desk = Desk::of(film_that_listens());
    let file = desk.open.documents[0].document.media_sources()[0].content_key();
    desk.shows(&[file]);
    let keys = desk.keys(&service);
    let [drum, voice, wave] = &keys[..] else {
        panic!("ждали трёх дел: {keys:?}");
    };
    assert!(drum.starts_with("played:"), "{keys:?}");
    assert!(
        voice.ends_with("/motion") && wave.ends_with("/picture"),
        "{keys:?}"
    );

    let heard = &desk.open.documents[0];
    let project = heard.knowledge.hear(&heard.document);
    let sounds = project.unheard_sounds(&heard.knowledge);
    let file_sound = sounds.iter().find(|own| matches!(own, SoundKey::File(_)));
    desk.open
        .awaited
        .push(Question::Sound(*file_sound.unwrap()));
    assert_eq!(desk.keys(&service), [voice, drum, wave].map(String::clone));

    let known = &desk.open.documents[0].knowledge;
    desk.open.documents[0].knowledge = known.with_heard(known.heard().with(file, None));
    assert_eq!(desk.keys(&service), [drum.clone(), wave.clone()]);
}

/// Прокрутили мимо — рисунок больше не нужен. Но если дослушать осталось меньше половины, его дослушивают, и только его.
#[test]
fn what_is_nearly_heard_is_heard_out() {
    let service = Hear::default();
    let (project, songs) = library(3);
    let desk = Desk::of(project);
    desk.shows(&songs[..2]);
    assert_eq!(desk.keys(&service).len(), 2);
    desk.shows(&songs[2..]);
    assert_eq!(desk.keys(&service), [Sought::Drawing(songs[2]).key()]);
    *lock(&service.ending) = Some(songs[0]);
    let names = [songs[2], songs[0]].map(|own| Sought::Drawing(own).key());
    assert_eq!(desk.keys(&service), names);
}

/// Файлов тысяча, а на экране два десятка: называют только их, и круг не дороже оттого, что библиотека большая.
#[test]
fn a_library_of_a_thousand_songs_costs_what_is_seen() {
    let service = Hear::default();
    let (project, songs) = library(1_000);
    let desk = Desk::of(project);
    assert!(
        desk.keys(&service).is_empty(),
        "без окна волны никому не нужны"
    );
    desk.shows(&songs[500..520]);
    let began = Instant::now();
    let keys = desk.keys(&service);
    let spent = began.elapsed();
    assert_eq!(keys.len(), 20);
    eprintln!("круг при тысяче песен: {spent:?}");
    // Настоящее число печатается, а предел сторожит от случайного квадрата.
    assert!(spent < Duration::from_millis(20), "{spent:?}");
}
