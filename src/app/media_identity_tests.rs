//! Приёмка сессионных адресов содержимого через историю и реальные кадры приложения.

use super::tests::run_frame;
use super::*;
use crate::model::ids::MediaId;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::Project;
use crate::model::settings::ProjectSettings;
use crate::model::time::Time;
use crate::session::project::Destination;
use crate::test_support::FakeWriter;
use egui::Context;
use std::{path::Path, time::SystemTime};

fn content_of(app: &EditorApp, media: MediaId) -> PictureKey {
    app.document().media_source(media).unwrap().picture_key()
}

// Новый source после Undo не занимает ни прежнего MediaId, ни адреса прежней миниатюры.
#[test]
fn adding_a_source_after_undo_does_not_reuse_another_files_thumbnail() {
    let mut app = EditorApp::for_tests_with_project(
        AppConfig::default(),
        Project::new(ProjectSettings::default()),
    );
    let context = Context::default();
    let mut previous: Option<(PictureKey, egui::TextureId)> = None;
    for (index, name) in ["first.mp4", "second.mp4"].into_iter().enumerate() {
        let spec = MediaSourceSpec::new(
            name,
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(1),
        )
        .with_path(&format!("/review/{name}"));
        app.apply_actions(vec![EditorAction::Command(EditorCommand::AddMediaSource {
            spec,
        })]);
        let media = app.document().media_sources()[0].id();
        let content = content_of(&app, media);
        if let Some((old_content, _)) = previous {
            assert_ne!(content.media(), old_content.media());
            assert_ne!(content, old_content);
            assert!(app.library_media.thumbnail(content).is_none());
        }
        for frame in 0..12 {
            let _ = run_frame(
                &context,
                &mut app,
                Vec::new(),
                index as f64 * 2.0 + frame as f64 * 0.1,
            );
        }
        let texture = app.library_media.thumbnail(content).unwrap().id;
        if let Some((_, old_texture)) = previous {
            assert_ne!(texture, old_texture);
        }
        previous = Some((content, texture));
        app.apply_actions(vec![EditorAction::Undo]);
        assert!(app.document().media_sources().is_empty());
    }
}

// Сессионные номера не входят в содержимое файла проекта и не влияют на Dirty.
#[test]
fn relinking_back_to_the_saved_path_restores_saved_state() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let media = app.document().media_sources()[0].id();
    let relink = |path: &str| {
        EditorAction::Command(EditorCommand::RelinkMediaSource {
            media,
            path: path.to_owned(),
        })
    };
    app.apply_actions(vec![relink("/review/saved.mp4")]);
    let saved_content = content_of(&app, media);
    let file = Destination::FreeFile(Path::new("/review/film.fcreator"));
    let saving = app.controller.begin_save(file).ok().unwrap();
    let writer = FakeWriter::reporting(SystemTime::UNIX_EPOCH);
    let host = app.controller.host().clone();
    saving.carry_out(&host, &writer).unwrap();
    app.controller.look();
    app.apply_actions(vec![relink("/review/other.mp4")]);
    assert_eq!(app.controller.save_state(), crate::editor::SaveState::Dirty);
    app.apply_actions(vec![relink("/review/saved.mp4")]);
    assert_ne!(content_of(&app, media), saved_content);
    assert_eq!(app.controller.save_state(), crate::editor::SaveState::Saved);
}

// Новая ветка после Undo получает миниатюру нового файла, а не кэш прежней ветки.
#[test]
fn relink_after_undo_requests_and_presents_the_new_file_thumbnail() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = Context::default();
    let media = app
        .document()
        .media_sources()
        .iter()
        .find(|s| s.kind() == MediaKind::Video)
        .unwrap()
        .id();
    app.apply_actions(vec![EditorAction::Command(
        EditorCommand::RelinkMediaSource {
            media,
            path: "/review/B.mp4".into(),
        },
    )]);
    for index in 0..12 {
        let _ = run_frame(&context, &mut app, Vec::new(), index as f64 * 0.1);
    }
    let old_content = content_of(&app, media);
    let old_texture = app.library_media.thumbnail(old_content).unwrap().id;
    assert!(app.library_media.thumbnail(old_content).is_some());
    // Undo возвращает прежний снимок, а новая ветка не переиспользует адрес файла B.
    app.apply_actions(vec![EditorAction::Undo]);
    app.apply_actions(vec![EditorAction::Command(
        EditorCommand::RelinkMediaSource {
            media,
            path: "/review/C.mp4".into(),
        },
    )]);
    let new_content = content_of(&app, media);
    assert_ne!(old_content, new_content);
    assert!(app.library_media.thumbnail(new_content).is_none());
    // Подтверждаем весь путь до текстуры: новая привязка действительно получает результат.
    for index in 0..12 {
        let _ = run_frame(&context, &mut app, Vec::new(), 2.0 + index as f64 * 0.1);
    }
    assert_ne!(
        app.library_media.thumbnail(new_content).unwrap().id,
        old_texture
    );
    // Redo восстанавливает адрес той же привязки, не выдавая ей новый номер.
    app.apply_actions(vec![EditorAction::Undo]);
    app.apply_actions(vec![EditorAction::Redo]);
    assert_eq!(content_of(&app, media), new_content);
}
