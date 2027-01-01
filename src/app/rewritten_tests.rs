//! Файл переэкспортировали под прежним именем, а проект в это время открыт: окно показывает новое само и говорит о том, чего не заметить.
use super::{
    editing_tests::{Window, seconds},
    sound_tests::add_sound,
};
use crate::{
    editor::DocumentOrigin,
    model::{ids::MediaId, media::MediaSource, project::Project},
    project_file::{LostFile, encode, load_document},
    session::services::media::pages::followed::Whereabouts,
    test_support::{TempDir, tone},
};
use media_engine::timeline::SeenContents;
use std::path::PathBuf;

/// Окно, в монтаже которого двенадцать секунд каждого из этих файлов.
struct Studio {
    window: Window,
    files: Vec<PathBuf>,
    folder: TempDir,
}

impl Studio {
    fn new(names: &[&str]) -> Self {
        let folder = TempDir::new("rewritten");
        let mut window = Window::new();
        window
            .app()
            .change_settings(|own| own.files_checked_milliseconds = 20);
        let files: Vec<PathBuf> = names.iter().map(|name| folder.file(name)).collect();
        for file in &files {
            std::fs::write(file, tone(12.0, 0.8)).unwrap();
            add_sound(&mut window, file.to_str().unwrap());
        }
        let looked_at = files.clone();
        window.wait_until("первого взгляда", |window| {
            let pages = window.app().engine_ports.pages();
            looked_at
                .iter()
                .all(|file| matches!(pages.whereabouts(file), Whereabouts::At(_)))
        });
        Self {
            window,
            files,
            folder,
        }
    }

    /// Подменяет файл целиком: недописанного никто не застанет.
    fn writes(&self, file: usize, length: f64) {
        let file = &self.files[file];
        let fresh = file.with_extension("fresh");
        std::fs::write(&fresh, tone(length, 0.2)).unwrap();
        std::fs::rename(&fresh, file).unwrap();
    }

    fn source(&mut self, file: usize) -> MediaSource {
        let path = self.files[file].to_str();
        let document = self.window.app().document();
        let mut sources = document.media_sources().iter();
        let own = sources.find(|own| own.asset_path() == path);
        own.unwrap().clone()
    }

    fn notice(&mut self) -> String {
        self.window
            .app()
            .state
            .last_notice
            .clone()
            .unwrap_or_default()
    }
}

/// Звук стал короче: волна и то, что играет, — уже новые, клип на месте, а сколько ему не хватает, сказано словами. Вернули прежнюю длину — о недостаче больше не говорят.
#[test]
fn a_shorter_file_is_told_and_its_clip_stays() {
    let mut studio = Studio::new(&["voice.wav"]);
    let before = studio.source(0);
    let clips = |studio: &mut Studio| studio.window.app().document().clip_count();
    let count = clips(&mut studio);
    let mut played = SeenContents::default();
    let montage = |studio: &mut Studio| {
        let player = studio.window.app().fake_playback();
        player.state().timeline.contents.clone()
    };
    assert!(played.replaced(&montage(&mut studio)).is_empty());
    studio.writes(0, 3.0);
    studio.window.wait_until("слов о файле", |window| {
        let notice = window.app().state.last_notice.as_deref();
        notice.is_some_and(|notice| notice.contains("shorter"))
    });
    // Источник в этом окне зовут полным путём.
    let expected = format!(
        "“{}” was replaced and is now shorter: 0:03.0 instead of 0:12.0. One clip reaches past its end and is empty there.",
        studio.files[0].display()
    );
    assert_eq!(studio.notice(), expected);
    let now = studio.source(0);
    assert_ne!(now.content_key(), before.content_key());
    assert_eq!(clips(&mut studio), count);
    studio.window.settle();
    let file = studio.files[0].clone();
    assert_eq!(played.replaced(&montage(&mut studio)), [file]);
    let content = now.content_key();
    // Волна на дорожке — уже тихого файла, а не прежнего громкого.
    studio.window.wait_until("новой волны", |window| {
        let app = window.app();
        let project = app.controller.project_turn();
        let hearing = app.engine_ports.heard().in_project(project);
        hearing.wave(content).is_some_and(|wave| {
            let peaks = wave.peaks().iter().map(|peak| peak.max());
            peaks.fold(0.0, f32::max) < 0.3
        })
    });
    studio.writes(0, 12.0);
    studio.window.wait_until("новых слов", |window| {
        let notice = window.app().state.last_notice.as_deref();
        notice.is_some_and(|notice| notice.contains("longer"))
    });
    assert!(!studio.notice().contains("past its end"));
}

/// Переэкспортировали сразу несколько дорожек: сказано обо всех, а не о последней. Та же длина — говорить не о чем.
#[test]
fn several_files_are_told_together() {
    let mut studio = Studio::new(&["voice.wav", "music.wav", "steps.wav"]);
    let same = studio.source(2).content_key();
    studio.writes(2, 12.0);
    let steps = studio.files[2].clone();
    studio.window.wait_until("третьего файла", |window| {
        let document = window.app().document();
        let mut sources = document.media_sources().iter();
        sources.any(|own| own.asset_path() == steps.to_str() && own.content_key() != same)
    });
    studio.window.settle();
    assert!(!studio.notice().contains("replaced"), "{}", studio.notice());
    studio.writes(0, 3.0);
    studio.writes(1, 20.0);
    studio.window.wait_until("обоих", |window| {
        window
            .app()
            .state
            .shows_notice("2 replaced files differ from before.")
    });
    let state = &studio.window.app().state;
    let lines = state.notice_detail().unwrap();
    for expected in [
        "voice.wav” was replaced and is now shorter",
        "music.wav” was replaced and is now longer",
    ] {
        assert!(lines.contains(expected), "{lines}");
    }
}

/// Файл подменили, пока проект был закрыт. Открыли — и слова те же, что у открытого.
#[test]
fn a_file_swapped_while_the_project_was_closed_is_told_about() {
    let mut studio = Studio::new(&["voice.wav"]);
    studio.writes(0, 11.0);
    studio.window.wait_until("первых слов", |window| {
        let notice = window.app().state.last_notice.as_deref();
        notice.is_some_and(|notice| notice.contains("0:11.0 instead of 0:12.0"))
    });
    let project = studio.folder.file("film.fcreator");
    let app = studio.window.app();
    std::fs::write(&project, encode(app.document()).unwrap()).unwrap();
    app.replace_document(Project::new(Default::default()), DocumentOrigin::New);
    studio.window.settle();
    studio.writes(0, 3.0);
    let opened = load_document(&project).unwrap().document;
    let app = studio.window.app();
    app.replace_document(opened, DocumentOrigin::New);
    studio.window.wait_until("слов о файле", |window| {
        let notice = window.app().state.last_notice.as_deref();
        notice.is_some_and(|notice| notice.contains("0:03.0 instead of"))
    });
    assert!(studio.notice().contains("One clip reaches past its end"));
}

/// Файла не было на месте, когда проект открыли: подключили диск — и карточка снова обычная, без перезапуска и без поисков.
#[test]
fn a_lost_file_that_returns_is_no_longer_missing() {
    let mut studio = Studio::new(&["voice.wav"]);
    let media: MediaId = studio.source(0).id();
    let file = studio.files[0].clone();
    std::fs::remove_file(&file).unwrap();
    let app = studio.window.app();
    let path = Some(file.to_str().unwrap().to_owned());
    app.save
        .is_settled(&app.controller, vec![LostFile { media, path }]);
    studio.window.settle();
    assert_eq!(studio.window.app().save.unresolved_sources(), [media]);
    std::thread::sleep(std::time::Duration::from_millis(100));
    studio.writes(0, 12.0);
    studio.window.wait_until("возвращения", |window| {
        window.app().save.unresolved_sources().is_empty()
    });
    assert_eq!(studio.source(0).duration(), seconds(12.0));
}
