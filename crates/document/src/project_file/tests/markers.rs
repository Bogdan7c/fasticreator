//! Маркеры в файле.
use crate::{
    editor::{EditorCommand, EditorController},
    model::{
        project::{Place, Project},
        settings::{FrameRate, ProjectSettings, SettingsEdit},
        time::Time,
    },
    project_file::{decode, encode},
};

/// Маркеры стоят в соседних кадрах, а частоту кадров понизили: теперь они ближе одного кадра. Проект открывается, и оба на
/// своих местах; двигать и удалять их можно по одному.
#[test]
fn close_markers_survive_a_lower_frame_rate() {
    let rate = |frames| SettingsEdit::FrameRate(FrameRate::new(frames, 1).unwrap());
    let mut editor = EditorController::new(Project::new(ProjectSettings::default()));
    let mut apply = |command| editor.apply(Place::MAIN, command).unwrap();
    apply(EditorCommand::EditProjectSettings {
        edits: vec![rate(50)],
    });
    let next_frame = FrameRate::new(50, 1).unwrap().frame_duration();
    let places = [Time::ZERO, next_frame];
    for at in places {
        apply(EditorCommand::AddMarker { at });
    }
    apply(EditorCommand::EditProjectSettings {
        edits: vec![rate(25)],
    });
    let opened = decode(&encode(editor.document()).unwrap()).unwrap();
    assert_eq!(&opened, editor.document());
    let stands: Vec<Time> = opened.markers().iter().map(|marker| marker.at()).collect();
    assert_eq!(stands, places);

    let mut editor = EditorController::new(opened);
    let [first, second] = [0, 1].map(|number| editor.document().markers()[number].id());
    let at = Time::try_from_secs_f64(1.0).unwrap();
    let moved = EditorCommand::MoveMarker { marker: second, at };
    editor.apply(Place::MAIN, moved).unwrap();
    let removed = EditorCommand::DeleteMarker { marker: first };
    editor.apply(Place::MAIN, removed).unwrap();
    assert_eq!(editor.document().markers()[0].at(), at);
}
