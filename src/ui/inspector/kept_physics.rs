//! Нарисовать падение впрок и закрепить его физику за проектом: на другом компьютере она сыграет так же.
use super::{
    knobs::{GroupAtFirst, group_header},
    particles::note,
    rows::Edits,
};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::project::Clip,
    state::kept_physics::{KeptPhysicsFiles, KeptPhysicsView, KeptPhysicsWork, PhysicsNeeds},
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
    if let Some((_, share)) = &view.working {
        ui.add(ProgressBar::new(*share).show_percentage());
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
        let mut button = |text: &str, hint: &str, when: Availability, request: EditorActionRequest| {
            let button = labelled_button(row, None, text, ButtonLook::Raised, when, config);
            let button = button.leads_to(request.leads_to());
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
        const KEEPS: &str = "Save the calculated physics next to the project. On another computer it will play exactly the same";
        const UPDATE: &str = "Update the kept physics";
        let to_keep = match view.files {
            KeptPhysicsFiles::Nothing => Some(("Keep with project", KEEPS)),
            KeptPhysicsFiles::Outdated | KeptPhysicsFiles::Damaged => Some((UPDATE, KEEPS)),
            KeptPhysicsFiles::ForFormerLook => Some((
                UPDATE,
                "Write the same motion down for the new look. Nothing is calculated again",
            )),
            KeptPhysicsFiles::DamagedFromElsewhere => Some((
                UPDATE,
                "Calculate the physics on this computer and keep it. Things will fall a little differently than in the damaged file",
            )),
            // Привезти не вышло: ждать прежнего диска человек не обязан.
            KeptPhysicsFiles::LeftBehind if view.problem.is_some() => {
                Some(("Keep with project", KEEPS))
            }
            // Пока смотрят, предлагать нечего: файл, может быть, уже лежит.
            KeptPhysicsFiles::Checking
            | KeptPhysicsFiles::Kept(_)
            | KeptPhysicsFiles::Unreadable
            | KeptPhysicsFiles::FolderUnreadable
            | KeptPhysicsFiles::LeftBehind => None,
        };
        if let Some((text, hint)) = to_keep {
            button(
                text,
                hint,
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
            KeptPhysicsFiles::Kept(_)
                | KeptPhysicsFiles::ForFormerLook
                | KeptPhysicsFiles::Damaged
                | KeptPhysicsFiles::DamagedFromElsewhere
                | KeptPhysicsFiles::Outdated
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

/// Чего ждёт сохранение. Без этого предметы упали бы иначе, чем в готовом ролике.
fn waiting_text(needs: PhysicsNeeds, clip: &str, share: f32) -> String {
    let percent = (share * 100.0).floor();
    let doing = match needs {
        PhysicsNeeds::Outline => format!("Cutting out “{clip}”… {percent}%"),
        PhysicsNeeds::Cover => {
            format!("Finding what passes in front of “{clip}”… {percent}%")
        }
        PhysicsNeeds::SteadyPath => format!("Stabilizing… {percent}%"),
    };
    format!("{doing}. Things here depend on it, so the physics is saved right after")
}

fn standing_text(view: &KeptPhysicsView) -> String {
    let text = match (&view.working, view.files) {
        (Some((KeptPhysicsWork::Frames, _)), _) => "Rendering the frames where things fall…",
        (Some((KeptPhysicsWork::File, _)), _) => "Saving the physics next to the project…",
        (Some((KeptPhysicsWork::Waits { needs, clip }, share)), _) => {
            return waiting_text(*needs, clip, *share);
        }
        (None, KeptPhysicsFiles::Kept(bytes)) => {
            return format!("Kept with the project, {}", size_text(bytes));
        }
        (None, KeptPhysicsFiles::ForFormerLook) => {
            "The physics was kept for the former look. It plays here, but on another computer it would be calculated again"
        }
        (None, KeptPhysicsFiles::Damaged) => {
            "The file with the kept physics is damaged, so it is not used"
        }
        (None, KeptPhysicsFiles::DamagedFromElsewhere) => {
            "The file with the kept physics is damaged, so it is not used. It was calculated on another computer, and here things fall a little differently. If you have a copy of the file, put it back"
        }
        (None, KeptPhysicsFiles::Unreadable) => {
            "The file with the kept physics cannot be read right now"
        }
        (None, KeptPhysicsFiles::FolderUnreadable) => {
            "The folder with the kept physics cannot be read right now, so it is not known what is in it"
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
        assert!(told(KeptPhysicsFiles::ForFormerLook).contains("former look"));
        let [here, elsewhere] = [
            KeptPhysicsFiles::Damaged,
            KeptPhysicsFiles::DamagedFromElsewhere,
        ]
        .map(told);
        assert!(here.contains("damaged") && !here.contains("another computer"));
        assert!(elsewhere.contains("damaged") && elsewhere.contains("another computer"));
        assert!(told(KeptPhysicsFiles::Unreadable).contains("cannot be read"));
        assert!(told(KeptPhysicsFiles::FolderUnreadable).contains("folder"));
        assert!(told(KeptPhysicsFiles::Checking).contains("Checking"));
        assert!(told(KeptPhysicsFiles::LeftBehind).contains("former project file"));
        let working = KeptPhysicsView {
            working: Some((KeptPhysicsWork::File, 0.5)),
            files: KeptPhysicsFiles::Outdated,
            ..KeptPhysicsView::default()
        };
        assert!(standing_text(&working).contains("Saving"));
        let waits = |needs| KeptPhysicsView {
            working: Some((
                KeptPhysicsWork::Waits {
                    needs,
                    clip: "Floor".to_owned(),
                },
                0.846,
            )),
            ..working.clone()
        };
        let told = |needs| standing_text(&waits(needs));
        assert!(told(PhysicsNeeds::Outline).starts_with("Cutting out “Floor”… 84%"));
        assert!(told(PhysicsNeeds::Cover).contains("in front of “Floor”… 84%"));
        assert!(told(PhysicsNeeds::SteadyPath).starts_with("Stabilizing… 84%"));
    }
}
