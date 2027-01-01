//! Отслеженные предметы и привязки в файле проекта.
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        mask::{MaskOwner, MaskShape, MaskTemplate, MaskVector},
        project::{MaskEdit, Project, TrackingEdit},
        steadiness::{EdgeCover, Steadiness, SteadyMode},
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

/// Клип, на котором предмет показали, сохраняется вместе с ним. В проекте, записанном раньше, его нет: предмет читается как прежде, и при новой записи о клипе ничего не выдумывают.
#[test]
fn the_clip_an_object_was_shown_on_survives_the_file() {
    let scene = Scene::new();
    let shown_on = |project: &Project| {
        let object = project.tracked_objects().iter().next().unwrap();
        object.shown_on()
    };
    let mut file = file_of(&scene.project);
    assert!(
        file["project"]["objects"][0].get("shown_on").is_none(),
        "{file}"
    );
    assert_eq!(shown_on(&read(&file).unwrap()), None);
    file["project"]["objects"][0]["shown_on"] = json!(scene.clip.value());
    let project = read(&file).unwrap();
    assert_eq!(shown_on(&project), Some(scene.clip));
    assert_eq!(
        file_of(&project)["project"]["objects"],
        file["project"]["objects"]
    );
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
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
    let edit = TrackingEdit::Surface {
        object: scene.object,
        edit: FitEdit::Put {
            at: seconds(1.0),
            corners: OUTLINE.corners(),
        },
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
    let path = scene.project.tracked_objects().get(scene.object).unwrap();
    let edit = TrackingEdit::Mend {
        object: scene.object,
        path: path.path().clone(),
        checked: Some(seconds(4.5)),
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
    let follow = *scene.project.clip(scene.title).unwrap().follow().unwrap();
    let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    let owner = MaskOwner::Clip;
    let add = MaskEdit::Add { owner, template };
    scene
        .project
        .edit_clip_mask(scene.clip, add, &Knowledge::default())
        .unwrap();
    let mask = scene.project.clip(scene.clip).unwrap().masks().masks()[0].id();
    let link = MaskEdit::Follow {
        mask,
        follow: Some(follow),
        seen_at: seconds(1.0),
    };
    scene
        .project
        .edit_clip_mask(scene.clip, link, &Knowledge::default())
        .unwrap();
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

#[test]
fn stabilization_survives_the_file_and_lets_a_lost_object_go() {
    let mut scene = Scene::new();
    let plain = file_of(&scene.project);
    assert!(plain["project"]["tracks"][1]["clips"][0]["steadiness"].is_null());
    let wish = Steadiness::default()
        .with_strength(72.0)
        .with_edges(EdgeCover::Zoom)
        .with_most_zoom(8.0);
    for mode in [
        SteadyMode::Smooth,
        SteadyMode::Tripod,
        SteadyMode::Object(scene.object),
    ] {
        let wish = Some(wish.with_mode(mode));
        scene.project.set_clip_steadiness(scene.clip, wish).unwrap();
        let project = read(&file_of(&scene.project)).unwrap();
        assert_eq!(project, scene.project);
        assert_eq!(
            project.clip(scene.clip).unwrap().steadiness(),
            wish.as_ref()
        );
    }
    let mut lost = file_of(&scene.project);
    lost["project"]["objects"] = json!([]);
    let project = read(&lost).unwrap();
    assert!(project.clip(scene.clip).unwrap().steadiness().is_none());
}
