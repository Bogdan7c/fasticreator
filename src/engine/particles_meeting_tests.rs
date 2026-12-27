//! Частицы встречают клипы монтажа: от документа до готового кадра.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::MediaId,
    mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate},
    project::MaskEdit,
    settings::FrameSize,
    shape::{ShapeEdit, ShapeKnob},
    simulation::MeetingKind,
};
use crate::test_support::DirectEdits;

/// Полка посреди кадра на своей дорожке.
fn shelf(montage: &mut Montage, at: TimeRange) -> ClipId {
    let track = montage.project.add_track(TrackKind::Text, "shelf");
    let frame = montage.project.settings().frame_size();
    let shape = Shape::fitting(ShapeKind::Rectangle, frame);
    let spec = ClipSpec::shape(shape, at);
    let shelf = montage.project.add_clip(track, spec).unwrap();
    let mut style = montage.project.clip(shelf).unwrap().style().clone();
    style.set_scale_axes(150.0, 40.0);
    montage
        .project
        .set_clip_style(shelf, style, &Knowledge::default())
        .unwrap();
    shelf
}

/// Дождь прямо вниз и весь в одной плоскости: видно, кого он задел.
fn shower(montage: &mut Montage, at: TimeRange) -> ClipId {
    let rain = pour(montage, "rain", at);
    for (own, value) in [
        (ParticleKnob::Wind, 0.0),
        (ParticleKnob::Spread, 0.0),
        (ParticleKnob::Depth, 0.0),
        (ParticleKnob::OwnSize, 24.0),
        (ParticleKnob::Stretch, 0.0),
    ] {
        knob(montage, rain, own, value.into());
    }
    rain
}

fn lands_on(montage: &mut Montage, particles: ClipId, object: ClipId) {
    montage
        .project
        .set_particle_meeting(particles, MeetingKind::LandsOn, Some(object))
        .unwrap();
}

fn hide(montage: &mut Montage, clip: ClipId) {
    montage
        .project
        .set_clips_enabled(&[clip], false, LinkPolicy::PreserveLinks)
        .unwrap();
}

/// Сколько светится между строками `from` и `to` посередине кадра.
fn lit_between(pixels: &Pixels, from: usize, to: usize) -> usize {
    let dots = pixels.tight();
    let rows = dots.chunks(4 * 640).skip(from).take(to - from);
    let middle = rows.flat_map(|row| row.chunks(4).skip(260).take(120));
    middle.filter(|dot| dot[0] > 60).count()
}

/// Выключенный клип по-прежнему останавливает дождь: это невидимая полка.
#[test]
fn rain_stops_at_a_shape() {
    let mut montage = montage();
    let shelf = shelf(&mut montage, range(0.0, 6.0));
    let rain = shower(&mut montage, range(0.0, 6.0));
    hide(&mut montage, shelf);
    let below = |montage: &Montage| lit_between(&shoot(montage, 3.0), 260, 350);
    let open = below(&montage);
    assert!(open > 30, "{open}");
    lands_on(&mut montage, rain, shelf);
    assert_eq!(below(&montage), 0);
    // Над полкой льёт как прежде.
    assert!(lit_between(&shoot(&montage, 3.0), 10, 100) > 30);
    // Полку сдвинули вбок: под ней снова льёт.
    let mut style = montage.project.clip(shelf).unwrap().style().clone();
    style.pos_x = 900.0;
    montage
        .project
        .set_clip_style(shelf, style, &Knowledge::default())
        .unwrap();
    assert!(below(&montage) > 30);
}

/// Дождь появился вместе с полкой: на первом кадре внутри неё и под ней уже сухо.
#[test]
fn the_first_frame_is_already_dry() {
    let mut montage = montage();
    let shelf = shelf(&mut montage, range(1.0, 6.0));
    let rain = shower(&mut montage, range(1.0, 6.0));
    hide(&mut montage, shelf);
    lands_on(&mut montage, rain, shelf);
    assert_eq!(lit_between(&shoot(&montage, 1.0), 200, 350), 0);
}

fn film(montage: &mut Montage) -> (MediaId, ClipId) {
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("person.mp4", streams, seconds(60.0))
        .with_path("/media/person.mp4")
        .with_video_frame_size(FrameSize::new(1920, 1080).unwrap());
    let media = montage.project.add_source(spec).unwrap();
    let spec = ClipSpec::media_stream(
        "person",
        media,
        MediaKind::Video,
        range(0.0, 6.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    let clip = montage.project.add_clip(montage.video, spec).unwrap();
    (media, clip)
}

/// Снятый клип останавливает дождь своим силуэтом, а сам файл для этого не читают: его здесь и нет.
#[test]
fn rain_stops_at_the_silhouette_of_a_video() {
    let mut montage = montage();
    let (_, person) = film(&mut montage);
    let rain = shower(&mut montage, range(0.0, 6.0));
    hide(&mut montage, person);
    lands_on(&mut montage, rain, person);
    let project = &montage.project;
    assert!(project.needs_silhouette(project.clip(person).unwrap()));
    // Пока предмет не показали, дождь идёт насквозь.
    assert!(lit_between(&shoot(&montage, 3.0), 260, 350) > 30);

    let mut template = MaskTemplate::centered(MaskShape::Rectangle, (1920.0, 1080.0));
    template.values = template
        .values
        .with(MaskParameter::Width, 700.0)
        .with(MaskParameter::Height, 200.0);
    let edit = MaskEdit::Add {
        owner: MaskOwner::Silhouette,
        template,
    };
    montage.project.edit_clip_mask(person, edit).unwrap();
    let project = &montage.project;
    assert!(!project.needs_silhouette(project.clip(person).unwrap()));
    assert_eq!(lit_between(&shoot(&montage, 3.0), 260, 350), 0);
    // Разрезанный клип держит дождь обеими половинами.
    let half = montage.project.split_clip(person, seconds(2.0)).unwrap();
    let own = montage.project.clip(rain).unwrap().simulation().unwrap();
    assert!(own.met(MeetingKind::LandsOn).contains(&half));
    assert_eq!(lit_between(&shoot(&montage, 3.0), 260, 350), 0);
}

/// Кто закрывает собой дальние частицы, тот их и закрывает; выключенный — нет.
#[test]
fn a_cloud_goes_behind_a_clip() {
    let mut montage = montage();
    let rain = shower(&mut montage, range(0.0, 6.0));
    let shelf = shelf(&mut montage, range(0.0, 6.0));
    // На чёрной фигуре дождь виден.
    let black = KnobValue::Color([0.0, 0.0, 0.0, 1.0]);
    let black = [(ShapeKnob::FillColor.id(), black)].into();
    montage
        .project
        .edit_clip_shape(shelf, ShapeEdit::Values(black))
        .unwrap();
    let on_shelf = |montage: &Montage| lit_between(&shoot(montage, 3.0), 170, 190);
    let open = on_shelf(&montage);
    assert!(open > 20, "{open}");
    let behind = MeetingKind::GoesBehind;
    let project = &mut montage.project;
    project
        .set_particle_meeting(rain, behind, Some(shelf))
        .unwrap();
    assert_eq!(on_shelf(&montage), 0);
    assert!(lit_between(&shoot(&montage, 3.0), 260, 350) > 20);
    hide(&mut montage, shelf);
    assert!(on_shelf(&montage) > 20);
}

/// Искры титра, у которого своего края нет: он известен только по картинке.
#[test]
fn sparks_fly_from_the_letters() {
    let mut montage = montage();
    let track = montage.project.add_track(TrackKind::Text, "title");
    let spec = ClipSpec::text("IIIII", "IIIII", range(0.0, 4.0));
    let title = montage.project.add_clip(track, spec).unwrap();
    let sparks = pour(&mut montage, "sparks", range(0.0, 4.0));
    let origin = KnobValue::Choice(Id::new("inside").unwrap());
    knob(&mut montage, sparks, ParticleKnob::Origin, origin);
    knob(&mut montage, sparks, ParticleKnob::Speed, 0.0.into());
    knob(&mut montage, sparks, ParticleKnob::Gravity, 0.0.into());
    knob(&mut montage, sparks, ParticleKnob::Depth, 0.0.into());
    knob(&mut montage, sparks, ParticleKnob::OwnSize, 12.0.into());
    knob(&mut montage, sparks, ParticleKnob::Rate, 900.0.into());
    montage.project.set_particle_source(sparks, title).unwrap();
    let mut only_title = copy_of(&montage);
    hide(&mut only_title, sparks);
    let letters = shoot(&only_title, 2.0).tight();
    hide(&mut montage, title);
    let shown = shoot(&montage, 2.0).tight();
    // Искра крупнее точки и чуть выходит за край буквы.
    let is_near_letter = |at: usize| {
        let near = |shift: i64| {
            let at = usize::try_from(at as i64 + shift).unwrap_or(0) * 4;
            letters.get(at).is_some_and(|light| *light > 60)
        };
        (-3..=3).any(|down| (-3..=3).any(|right| near(down * 640 + right)))
    };
    let sparks = shown.chunks(4).enumerate();
    let bright: Vec<bool> = sparks
        .filter(|(_, spark)| spark[0] > 120)
        .map(|(at, _)| is_near_letter(at))
        .collect();
    let on_letters = bright.iter().filter(|is_on| **is_on).count();
    let all = bright.len();
    assert!(
        all > 100 && on_letters * 100 > all * 97,
        "{on_letters} из {all}"
    );
}

/// Источник уехал: со следом вылетевшие раньше остались, где были, а без него уехало всё облако.
#[test]
fn a_trail_stays_behind_a_moving_source() {
    let seen_on_the_left = |leaves_trail: bool| {
        let mut montage = montage();
        let sparks = pour(&mut montage, "sparks", range(0.0, 4.0));
        for (own, value) in [
            (ParticleKnob::Speed, 0.0),
            (ParticleKnob::Gravity, 0.0),
            (ParticleKnob::Life, 3.0),
            (ParticleKnob::Flutter, 0.0),
        ] {
            knob(&mut montage, sparks, own, value.into());
        }
        let trail = KnobValue::Flag(leaves_trail);
        knob(&mut montage, sparks, ParticleKnob::Trail, trail);
        for (at, x) in [(0.0, -600.0), (2.0, 600.0)] {
            montage
                .project
                .set_clip_keyframe(
                    sparks,
                    KeyframeParameter::Position,
                    seconds(at),
                    MaskVector::new(x, 0.0),
                )
                .unwrap();
        }
        let pixels = shoot(&montage, 2.0).tight();
        let dots = pixels.chunks(4).enumerate();
        dots.filter(|(at, dot)| at % 640 < 400 && dot[0] > 60)
            .count()
    };
    assert!(seen_on_the_left(true) > 100);
    assert_eq!(seen_on_the_left(false), 0);
}

/// Клип со следом, который никуда не едет, рисует тех же частиц, что и без него.
#[test]
fn a_still_trail_changes_nothing() {
    let mut montage = montage();
    let sparks = pour(&mut montage, "sparks", range(0.0, 4.0));
    let mut style = montage.project.clip(sparks).unwrap().style().clone();
    style.set_scale_axes(60.0, 60.0);
    style.pos_x = 200.0;
    montage
        .project
        .set_clip_style(sparks, style, &Knowledge::default())
        .unwrap();
    knob(&mut montage, sparks, ParticleKnob::Flutter, 0.0.into());
    knob(&mut montage, sparks, ParticleKnob::Depth, 0.0.into());
    let with_trail = shoot(&montage, 2.0);
    let trail = KnobValue::Flag(false);
    knob(&mut montage, sparks, ParticleKnob::Trail, trail);
    let without = shoot(&montage, 2.0);
    let apart = difference(&with_trail, &without);
    assert!(apart < 0.6, "{apart}");
}
