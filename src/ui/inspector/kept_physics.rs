//! Посчитать физику впрок и закрепить её за проектом: на другом компьютере она сыграет так же.
use super::{
    knobs::{GroupAtFirst, group_header},
    particles::note,
    rows::Edits,
};
use crate::{
    config::AppConfig,
    model::project::Clip,
    state::kept_physics::{KeptPhysicsPlace, KeptPhysicsView},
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
        note(ui, config, &format!("Could not save it: {problem}"));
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
        if !view.is_prepared && view.kept.is_none() {
            button(
                "Prepare now",
                "Calculate all the physics here in export quality. Playback and the export will take it ready",
                availability,
                EditorActionRequest::PreparePhysics,
            );
        }
        if view.kept.is_none() {
            let where_to_keep = if view.is_project_saved {
                availability
            } else {
                Availability::disabled(
                    "Save the project first: the physics is kept next to its file",
                )
            };
            let text = if view.is_outdated {
                "Update the kept physics"
            } else {
                "Keep with project"
            };
            button(
                text,
                "Save the calculated physics next to the project. On another computer it will play exactly the same",
                where_to_keep,
                EditorActionRequest::KeepPhysics,
            );
        }
        if view.kept.is_some() || view.is_outdated {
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
    match (view.working, view.kept) {
        (Some((KeptPhysicsPlace::Cache, _)), _) => "Preparing the physics…".to_owned(),
        (Some((KeptPhysicsPlace::Project, _)), _) => "Saving the physics next to the project…".into(),
        (None, Some(bytes)) => format!("Kept with the project, {}", size_text(bytes)),
        (None, None) if view.is_outdated && view.is_prepared => {
            "Ready on this computer. The physics kept with the project is out of date".to_owned()
        }
        (None, None) if view.is_outdated => {
            "The physics kept with the project is out of date, so it is not used".to_owned()
        }
        (None, None) if view.is_prepared => "Ready in export quality on this computer".to_owned(),
        (None, None) => {
            "Physics is calculated by itself. Keep it with the project to get the very same motion on another computer"
                .to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Устаревшее не выдаётся за закреплённое, а место на диске видно.
    #[test]
    fn the_state_is_told_in_plain_words() {
        let view = KeptPhysicsView {
            kept: Some(84_000_000),
            ..KeptPhysicsView::default()
        };
        assert_eq!(standing_text(&view), "Kept with the project, 84.0 MB");
        let outdated = KeptPhysicsView {
            is_outdated: true,
            is_prepared: true,
            ..KeptPhysicsView::default()
        };
        assert!(standing_text(&outdated).contains("out of date"));
        let working = KeptPhysicsView {
            working: Some((KeptPhysicsPlace::Project, 0.5)),
            is_outdated: true,
            ..KeptPhysicsView::default()
        };
        assert!(standing_text(&working).contains("Saving"));
    }
}
