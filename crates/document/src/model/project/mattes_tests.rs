use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    project::{ClipSpec, LinkPolicy, TrackKind},
    shape::{Shape, ShapeKind},
    time::{Time, TimeRange},
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(secs(start), secs(end)).unwrap()
}

/// Титр над плашкой; под ними фон. У каждого своя дорожка.
struct Scene {
    project: Project,
    title: ClipId,
    plate: ClipId,
    ground: ClipId,
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let [top, middle, bottom] = ["T3", "T2", "T1"].map(|name| {
            let place = project.tracks().len();
            let track = project.add_track(TrackKind::Text, name);
            assert_eq!(project.tracks()[place].id(), track);
            track
        });
        let title = project
            .add_clip(top, ClipSpec::text("Title", "Anna", range(0.0, 4.0)))
            .unwrap();
        let mut shape = |track, kind| {
            let spec = ClipSpec::shape(Shape::new(kind), range(0.0, 4.0));
            project.add_clip(track, spec).unwrap()
        };
        let plate = shape(middle, ShapeKind::Rectangle);
        let ground = shape(bottom, ShapeKind::Ellipse);
        Self {
            project,
            title,
            plate,
            ground,
        }
    }

    /// Плашка вырезана титром.
    fn cut() -> Self {
        let mut scene = Self::new();
        let changed = scene.cut_by(scene.plate, scene.title);
        assert_eq!(changed, Ok(EditOutcome::Changed));
        scene
    }

    fn cut_by(&mut self, clip: ClipId, source: ClipId) -> Result<EditOutcome, ClipOpError> {
        let matte = Matte::new(source, MatteReading::Shape);
        self.project.set_clip_matte(clip, Some(matte))
    }

    fn pieces(&self, clip: ClipId) -> Vec<ClipId> {
        let matte = self.project.clip(clip).unwrap().matte();
        matte.map(|matte| matte.pieces.clone()).unwrap_or_default()
    }
}

/// Первым предлагают клип прямо над этим, а вырезанный титр ищет плашку прямо под собой.
#[test]
fn the_nearest_clip_is_offered_first() {
    let scene = Scene::new();
    let offered = |clip| {
        let found = scene.project.mattes_for(clip);
        found.into_iter().map(Clip::id).collect::<Vec<_>>()
    };
    assert_eq!(offered(scene.ground), [scene.plate, scene.title]);
    assert_eq!(offered(scene.plate), [scene.title, scene.ground]);
    let below = scene.project.clip_under(scene.title).map(Clip::id);
    assert_eq!(below, Some(scene.plate));
    assert!(scene.project.clip_under(scene.ground).is_none());
}

/// Маска прячется, пока её не попросят показать хотя бы для одного из вырезанных.
#[test]
fn a_mask_is_hidden_until_it_is_asked_to_show() {
    let mut scene = Scene::cut();
    scene.cut_by(scene.ground, scene.title).unwrap();
    assert!(scene.project.hidden_mattes().contains(&scene.title));
    let shown = Matte {
        shows_source: true,
        ..Matte::new(scene.title, MatteReading::Shape)
    };
    scene
        .project
        .set_clip_matte(scene.ground, Some(shown))
        .unwrap();
    assert!(scene.project.hidden_mattes().is_empty());
}

/// Ни собой, ни по кругу клип не вырезать, и отказ ничего не меняет.
#[test]
fn a_circle_of_masks_is_refused() {
    let mut scene = Scene::cut();
    scene.cut_by(scene.ground, scene.plate).unwrap();
    let before = scene.project.clone();
    for (clip, source) in [
        (scene.title, scene.title),
        (scene.title, scene.plate),
        (scene.title, scene.ground),
    ] {
        assert_eq!(
            scene.cut_by(clip, source),
            Err(ClipOpError::MatteRejected),
            "{clip:?} картинкой {source:?}"
        );
    }
    assert_eq!(scene.project, before);
    assert_eq!(scene.project.mattes_for(scene.title), Vec::<&Clip>::new());
}

/// Разрезанная маска вырезает обеими половинами, а удалённая отпускает клип.
#[test]
fn a_mask_survives_a_cut_and_leaves_with_its_clip() {
    let mut scene = Scene::cut();
    let right = scene.project.split_clip(scene.title, secs(2.0)).unwrap();
    assert_eq!(scene.pieces(scene.plate), [scene.title, right]);
    scene
        .project
        .delete_clip(scene.title, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    assert_eq!(scene.pieces(scene.plate), [right]);
    scene
        .project
        .delete_clip(right, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    assert_eq!(scene.project.clip(scene.plate).unwrap().matte(), None);
}

/// В графику маска уходит вместе с тем, что вырезает, и выходит оттуда вместе с ним.
#[test]
fn a_mask_goes_into_a_graphic_and_back() {
    let mut scene = Scene::cut();
    let folded = scene
        .project
        .fold_into_compound(
            &[scene.plate],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert!(scene.project.clip(scene.title).is_none(), "титр внутри");
    let released = scene
        .project
        .unfold_compounds(
            &folded.clips,
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let cut = released.clips.iter().find_map(|clip| {
        let clip = scene.project.clip(*clip)?;
        clip.matte().map(|matte| matte.pieces.clone())
    });
    let source = scene.project.clip(cut.unwrap()[0]).unwrap();
    assert_eq!(source.title(), "Anna");
}

/// Свернули саму маску: вырезает теперь графика, а развернули — всё, что в ней было.
#[test]
fn a_folded_mask_still_masks() {
    let mut scene = Scene::cut();
    let folded = scene
        .project
        .fold_into_compound(
            &[scene.title],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(scene.pieces(scene.plate), folded.clips);
    let released = scene
        .project
        .unfold_compounds(
            &folded.clips,
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(scene.pieces(scene.plate), released.clips);
}
