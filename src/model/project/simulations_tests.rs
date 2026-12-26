use super::*;
use crate::model::{
    media::MediaKind,
    project::{ClipEdge, ClipSpec, GapPolicy, LinkPolicy, TrackKind},
    shape::{Shape, ShapeKind},
    simulation::{MOST_FORCES, ParticlePreset},
    time::TimeRange,
};
use property::Id;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Снег и звезда на своих дорожках.
fn scene() -> (Project, ClipId, ClipId) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(secs(1.0), secs(5.0)).unwrap();
    let frame = project.settings().frame_size();
    let snow = ParticlePreset::find(Id::new("snow").unwrap()).unwrap();
    let snow = ClipSpec::simulation(snow.name(), snow.simulation(frame), range);
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range);
    let [snow, star] = [snow, star].map(|spec| {
        let track = project.add_track(TrackKind::Text, "T");
        project.add_clip(track, spec).unwrap()
    });
    (project, snow, star)
}

const HERE: (MaskVector, f32) = (MaskVector::ZERO, 100.0);

/// Отказ ничего не меняет: ни у фигуры без частиц, ни у частиц с негодным источником.
#[test]
fn refusals_leave_the_project_alone() {
    let (mut project, snow, star) = scene();
    let before = project.clone();
    let force = project.add_particle_force(star, ForcePush::Blow, HERE);
    assert_eq!(force, Err(ClipOpError::NoParticles));
    assert_eq!(
        project.set_particle_source(snow, snow),
        Err(ClipOpError::ParticleClipRejected)
    );
    assert_eq!(
        project.set_particle_clip(snow, snow),
        Err(ClipOpError::ParticleClipRejected)
    );
    let sound = project
        .add_media_source("a.wav", MediaKind::Audio, secs(4.0))
        .unwrap();
    assert!(project.set_particle_media(snow, sound).is_err());
    assert_eq!(project.clip(snow), before.clip(snow));
    assert_eq!(project.clip(star), before.clip(star));
}

#[test]
fn forces_run_out_and_their_numbers_come_back() {
    let (mut project, snow, _) = scene();
    for _ in 0..MOST_FORCES {
        project
            .add_particle_force(snow, ForcePush::Attract, HERE)
            .unwrap();
    }
    let extra = project.add_particle_force(snow, ForcePush::Attract, HERE);
    assert_eq!(extra, Err(ClipOpError::TooManyForces));
    let first = ForceNumber::new(1).unwrap();
    project.remove_particle_force(snow, first).unwrap();
    project
        .add_particle_force(snow, ForcePush::Attract, HERE)
        .unwrap();
}

/// Источник и картинка — это ссылки: удалённый клип из них уходит, а половины разрезанного остаются обе.
#[test]
fn links_follow_the_life_of_a_clip() {
    let (mut project, snow, star) = scene();
    project.set_particle_source(snow, star).unwrap();
    project.set_particle_clip(snow, star).unwrap();
    let half = project.split_clip(star, secs(3.0)).unwrap();
    let pieces = |project: &Project| {
        let own = project.clip(snow).unwrap().simulation().unwrap();
        let Some(ParticlePicture::Clips(pieces)) = own.picture() else {
            return Vec::new();
        };
        assert_eq!(own.source(), pieces);
        pieces.clone()
    };
    assert_eq!(pieces(&project), [star, half]);
    project
        .delete_clips(&[star], GapPolicy::Keep, LinkPolicy::PreserveLinks)
        .unwrap();
    // Команда редактора зовёт это после каждой правки.
    project.drop_lost_parents();
    assert_eq!(pieces(&project), [half]);
}

/// Своего конца у частиц нет: левый край уходит до начала монтажа, правый — сколько угодно.
#[test]
fn both_edges_of_a_cloud_are_free() {
    let (mut project, snow, _) = scene();
    project
        .trim_clip(snow, ClipEdge::Start, Time::ZERO)
        .unwrap();
    project
        .trim_clip(snow, ClipEdge::End, secs(4000.0))
        .unwrap();
    let range = project.clip(snow).unwrap().timeline();
    assert_eq!([range.start(), range.end()], [Time::ZERO, secs(4000.0)]);
}
