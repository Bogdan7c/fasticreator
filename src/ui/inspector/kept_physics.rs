//! Нарисовать падение впрок и закрепить его физику за проектом: на другом компьютере она сыграет так же.
use super::{
    knobs::{GroupAtFirst, group_header},
    particles::note,
    rows::Edits,
};
use crate::{
    config::AppConfig,
    model::project::Clip,
    state::kept_physics::{KeptPhysicsFiles, KeptPhysicsView, KeptPhysicsWork},
    ui::{editor_request::EditorActionRequest, settings::storage::size_text},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{ProgressBar, Ui};

/// Считают ли движение этого клипа или чего-нибудь на нём.
pub(super) fn takes_part(clip: &Clip) -> bool {
    let mut effects = clip.effects().instances().iter();
    clip.physics().is_some() || effects.any(|effect| effect.ripples().is_some())
}

/// Раздел закрыт, пока его не попросят: и без него всё считается само.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &KeptPhysicsView,
    availability: Availability,
    edits: &mut Edits,
) {
    if !group_header(ui, "Calculation", GroupAtFirst::Folded, config) {
        return;
    }
    if let Some((_, share)) = view.working {
        ui.add(ProgressBar::new(share).show_percentage());
    }
    note(ui, config, &standing_text(view));
    if let Some(problem) = &view.problem {
        note(ui, config, problem);
    }
    if view.working.is_some() {
        // Пока файл пишут, нажимать нечего.
        return;
    }
    ui.horizontal_wrapped(|row| {
        let mut button = |text: &str, hint: &str, when: Availability, request| {
            let button = labelled_button(row, None, text, ButtonLook::Raised, when, config);
            if button.on_hover_text(hint).clicked() {
                edits.request = Some(request);
            }
        };
        if !view.is_prepared {
            button(
                "Prepare now",
                "Render the frames where things fall ahead of time, so they play without stutter",
                availability,
                EditorActionRequest::PreparePhysics,
            );
        }
        let where_to_keep = if view.is_project_saved {
            availability
        } else {
            Availability::disabled("Save the project first: the physics is kept next to its file")
        };
        let to_keep = match view.files {
            KeptPhysicsFiles::Nothing => Some("Keep with project"),
            KeptPhysicsFiles::Outdated => Some("Update the kept physics"),
            // Пока смотрят, предлагать нечего: файл, может быть, уже лежит.
            KeptPhysicsFiles::Checking
            | KeptPhysicsFiles::Kept(_)
            | KeptPhysicsFiles::LeftBehind => None,
        };
        if let Some(text) = to_keep {
            button(
                text,
                "Save the calculated physics next to the project. On another computer it will play exactly the same",
                where_to_keep,
                EditorActionRequest::KeepPhysics,
            );
        }
        if view.files == KeptPhysicsFiles::LeftBehind {
            button(
                "Bring it here",
                "Copy the kept physics from the folder next to the former project file",
                where_to_keep,
                EditorActionRequest::BringPhysics,
            );
        }
        if view.is_shared {
            button(
                "Remove anyway",
                "The other variant will calculate this physics again when needed",
                availability,
                EditorActionRequest::ForgetSharedPhysics,
            );
        } else if matches!(
            view.files,
            KeptPhysicsFiles::Kept(_) | KeptPhysicsFiles::Outdated
        ) {
            button(
                "Remove from project",
                "Delete the kept physics. It will be calculated again when needed",
                availability,
                EditorActionRequest::ForgetKeptPhysics,
            );
        }
    });
}

fn standing_text(view: &KeptPhysicsView) -> String {
    let text = match (view.working, view.files) {
        (Some((KeptPhysicsWork::Frames, _)), _) => "Rendering the frames where things fall…",
        (Some((KeptPhysicsWork::File, _)), _) => "Saving the physics next to the project…",
        (None, KeptPhysicsFiles::Kept(bytes)) => {
            return format!("Kept with the project, {}", size_text(bytes));
        }
        (None, KeptPhysicsFiles::Checking) => "Checking the files next to the project…",
        (None, KeptPhysicsFiles::LeftBehind) => {
            "The kept physics stayed next to the former project file"
        }
        (None, KeptPhysicsFiles::Outdated) => {
            "The physics kept with the project is out of date, so it is not used"
        }
        (None, KeptPhysicsFiles::Nothing) if view.is_prepared => {
            "The frames are ready. Keep the physics with the project to get the very same motion on another computer"
        }
        (None, KeptPhysicsFiles::Nothing) => {
            "Physics is calculated by itself. Keep it with the project to get the very same motion on another computer"
        }
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Устаревшее не выдаётся за закреплённое, непроверенное — за отсутствующее, а место на диске видно.
    #[test]
    fn the_state_is_told_in_plain_words() {
        let told = |files| {
            standing_text(&KeptPhysicsView {
                files,
                is_prepared: true,
                ..KeptPhysicsView::default()
            })
        };
        let kept = told(KeptPhysicsFiles::Kept(84_000_000));
        assert_eq!(kept, "Kept with the project, 84.0 MB");
        assert!(told(KeptPhysicsFiles::Outdated).contains("out of date"));
        assert!(told(KeptPhysicsFiles::Checking).contains("Checking"));
        assert!(told(KeptPhysicsFiles::LeftBehind).contains("former project file"));
        let working = KeptPhysicsView {
            working: Some((KeptPhysicsWork::File, 0.5)),
            files: KeptPhysicsFiles::Outdated,
            ..KeptPhysicsView::default()
        };
        assert!(standing_text(&working).contains("Saving"));
    }
}
