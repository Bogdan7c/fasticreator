//! Отслеженные предметы и привязки в файле проекта.
use crate::{
    model::{
        mask::{MaskOwner, MaskShape, MaskTemplate, MaskVector},
        project::{MaskEdit, Project, TrackingEdit},
        tracking::{
            Corners, FitEdit,
            scene::{OUTLINE, Scene, seconds},
        },
    },
    project_file::{LoadError, read::decode, write::encode},
};
use serde_json::{Value, json};

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn read(file: &Value) -> Result<Project, LoadError> {
    decode(&serde_json::to_vec(file).unwrap())
}

#[test]
fn objects_and_links_survive_the_file() {
    let mut scene = Scene::tilting();
    scene.follow_from(1.5, |follow| {
        (follow.size, follow.surface, follow.goes_behind) = (true, true, true);
        follow.matches_footage = true;
    });
    let [a, b, c, d] = OUTLINE.corners().0;
    let edit = TrackingEdit::Surface {
        object: scene.object,
        edit: FitEdit::Put {
            at: seconds(2.0),
            corners: Corners([a, b.plus(MaskVector::new(0.0, 0.01)), c, d]),
        },
    };
    scene.project.edit_tracking(edit).unwrap();
    let edit = TrackingEdit::Surface {
        object: scene.object,
        edit: FitEdit::Put {
            at: seconds(1.0),
            corners: OUTLINE.corners(),
        },
    };
    scene.project.edit_tracking(edit).unwrap();
    let path = scene.project.tracked_objects().get(scene.object).unwrap();
    let edit = TrackingEdit::Mend {
        object: scene.object,
        path: path.path().clone(),
        checked: Some(seconds(4.5)),
    };
    scene.project.edit_tracking(edit).unwrap();
    let follow = *scene.project.clip(scene.title).unwrap().follow().unwrap();
    let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    let owner = MaskOwner::Clip;
    let add = MaskEdit::Add { owner, template };
    scene.project.edit_clip_mask(scene.clip, add).unwrap();
    let mask = scene.project.clip(scene.clip).unwrap().masks().masks()[0].id();
    let link = MaskEdit::Follow {
        mask,
        follow: Some(follow),
        seen_at: seconds(1.0),
    };
    scene.project.edit_clip_mask(scene.clip, link).unwrap();
    let file = file_of(&scene.project);
    assert_eq!(read(&file).unwrap(), scene.project);
    // Путь лежит одной строкой, а не десятью тысячами.
    assert!(file["project"]["objects"][0]["path"].is_string());
}

#[test]
fn broken_objects_are_named_and_lost_ones_let_go() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let whole = file_of(&scene.project);
    let mut broken = whole.clone();
    broken["project"]["objects"][0]["path"] = json!("0 0 0 1 0 s;oops");
    let name = "Car".to_owned();
    assert_eq!(read(&broken), Err(LoadError::BrokenTrackedObject { name }));
    // Углы, которые не могут быть плоскостью, — такая же порча.
    let mut crossed = whole.clone();
    let corners = json!([0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0]);
    crossed["project"]["objects"][0]["fit"] =
        json!({"main_ticks": 0, "keys": [{"at_ticks": 0, "corners": corners}]});
    assert!(read(&crossed).is_err());
    let mut lost = whole;
    lost["project"]["objects"] = json!([]);
    let project = read(&lost).unwrap();
    assert!(project.clip(scene.title).unwrap().follow().is_none());
}
