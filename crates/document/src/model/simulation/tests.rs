#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::ids::IdAllocator;
use crate::model::keyframe::KnobKeyframes;
use property::Interpolation;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn full_hd() -> FrameSize {
    FrameSize::new(1920, 1080).unwrap()
}

/// Имена в программе и в описаниях идут в одном порядке: ручку зовут по её месту в списке.
#[test]
fn names_and_descriptions_go_side_by_side() {
    let named = [
        (ParticleKnob::Amount, "amount"),
        (ParticleKnob::Flutter, "flutter"),
        (ParticleKnob::Colors, "colors"),
        (ParticleKnob::Tumble, "tumble"),
        (ParticleKnob::Origin, "origin"),
        (ParticleKnob::Earlier, "earlier"),
        (ParticleKnob::Course, "course"),
        (ParticleKnob::FlutterPace, "flutter_pace"),
        (ParticleKnob::FadeOut, "fade_out"),
        (ParticleKnob::Seed, "seed"),
        (ParticleKnob::Landing, "landing"),
        (ParticleKnob::StayTime, "stay_time"),
        (ParticleKnob::Heap, "heap"),
        (ParticleKnob::Trail, "trail"),
    ];
    for (knob, id) in named {
        assert_eq!(knob.id().as_str(), id);
    }
    assert_eq!(ParticleKnob::all().len(), ParticleKnob::Trail as usize + 1);
    let forces = ["push", "strength", "radius", "turn", "place"];
    for (knob, id) in ForceKnob::ALL.into_iter().zip(forces) {
        assert_eq!(knob.knob().id().as_str(), id);
    }
    let still = [ParticleKnob::Earlier, ParticleKnob::Seed];
    for knob in still {
        assert_eq!(knob.knob().interpolation(), Interpolation::Never);
    }
}

#[test]
fn every_preset_is_read_and_fits_the_frame() {
    let names: Vec<&str> = ParticlePreset::all()
        .iter()
        .map(ParticlePreset::name)
        .collect();
    assert_eq!(names[0], "Snow");
    assert!(names.contains(&"My picture"));
    for preset in ParticlePreset::all() {
        let usual = preset.simulation(full_hd());
        let large = preset.simulation(FrameSize::new(3840, 2160).unwrap());
        for knob in [
            ParticleKnob::OwnSize,
            ParticleKnob::OwnSpeed,
            ParticleKnob::Camera,
        ] {
            let [usual, large] = [&usual, &large].map(|own| own.number_at(knob, Time::ZERO));
            assert!(
                (large - usual * 2.0).abs() < 0.11,
                "{}: {usual} {large}",
                preset.name()
            );
        }
        // Снег идёт с той же частотой в любом кадре.
        let rate = |own: &Simulation| own.number_at(ParticleKnob::Rate, Time::ZERO);
        assert_eq!(rate(&usual), rate(&large));
        assert_eq!(ParticlePreset::find(preset.id()), Some(preset));
    }
}

fn windy() -> Simulation {
    let mut snow = ParticlePreset::all()[0].simulation(full_hd());
    let wind = ParticleKnob::Wind.id();
    for (at, speed) in [(1.0, 100.0), (3.0, 300.0)] {
        snow.upsert_key(wind, secs(at), &KnobValue::Number(speed))
            .unwrap();
    }
    snow
}

/// Отрезанное начало продолжает отвечать за то, что было до первого кадра.
#[test]
fn a_cut_beginning_is_remembered() {
    let whole = windy();
    let wind = |own: &Simulation, at: f64| {
        own.number_at(
            ParticleKnob::Wind,
            Time::from_ticks((at * secs(1.0).ticks() as f64) as i64),
        )
    };
    let cut = |own: &Simulation, from: f64| {
        let mut part = own.clone();
        part.remember(secs(from));
        part.keyframes = part.keyframes.window(secs(from), secs(20.0));
        part
    };
    let once = cut(&whole, 2.0);
    let twice = cut(&once, 2.0);
    for at in [-3.9, -2.5, -2.0, -1.1, -0.1, 0.0, 1.0] {
        let expected = wind(&whole, at + 4.0);
        assert!((wind(&twice, at) - expected).abs() < 0.5, "{at}");
        assert!((wind(&once, at + 2.0) - expected).abs() < 0.5, "{at}");
    }
    // До самого первого ключа держится его значение.
    assert_eq!(wind(&twice, -50.0), 100.0);

    // Вернули весь отрезанный кусок одним движением: ключи снова на своих местах, прошлого больше нет.
    let mut returned = twice.clone();
    returned.keyframes.shift_right(secs(4.0));
    returned.recall(secs(4.0));
    assert!(returned.past().is_empty());
    for at in [0.0, 0.9, 1.5, 2.2, 3.0, 3.9, 5.0] {
        let expected = wind(&whole, at);
        assert!((wind(&returned, at) - expected).abs() < 0.5, "{at}");
    }

    let mut grown = twice.clone();
    grown.recall(secs(2.0));
    assert_eq!(grown.past().spans().len(), 1);
    grown.recall(secs(5.0));
    assert!(grown.past().is_empty());
}

#[test]
fn a_still_cloud_has_no_past() {
    let mut snow = ParticlePreset::all()[0].simulation(full_hd());
    snow.remember(secs(2.0));
    assert!(snow.past().is_empty());
    assert!(!snow.changes_over_time());
    assert!(windy().changes_over_time());
}

#[test]
fn forces_come_and_go_with_their_knobs() {
    let (mut own, mut ids) = (Simulation::default(), IdAllocator::default());
    let place = MaskVector::new(10.4, -20.0);
    let mut add =
        |own: &mut Simulation, push, place, radius| own.add_force(ids.force(), push, place, radius);
    let first = add(&mut own, ForcePush::Vortex, place, 200.0).unwrap();
    let second = add(&mut own, ForcePush::Blow, place, 300.0).unwrap();
    let force = own.forces_at(Time::ZERO)[0];
    assert_eq!(force.push, ForcePush::Vortex);
    assert_eq!(force.place, MaskVector::new(10.0, -20.0));
    assert_eq!((force.radius, force.strength), (200.0, 1.0));
    let names = |force| -> Vec<String> {
        let knobs = own.force_knobs(force, Time::ZERO);
        knobs.iter().map(|knob| knob.name().to_owned()).collect()
    };
    assert!(!names(first).contains(&"Direction".to_owned()));
    assert!(names(second).contains(&"Direction".to_owned()));

    let strength = ForceKnob::Strength.id(first);
    own.upsert_key(strength, Time::ZERO, &KnobValue::Number(50.0))
        .unwrap();
    assert!(own.remove_force(first));
    assert!(!own.remove_force(first));
    assert_eq!(own.keyframes().track(strength), None);
    let third = add(&mut own, ForcePush::Attract, place, 1.0).unwrap();
    assert_eq!(
        (third.value(), own.force_name(third)),
        (3, "Force 3".to_owned()),
        "номер убранной силы никому не достаётся"
    );
    while add(&mut own, ForcePush::Attract, place, 1.0).is_some() {}
    assert_eq!(own.forces().count(), MOST_FORCES);
    let endless = MaskVector::new(f32::NAN, 0.0);
    let mut empty = Simulation::default();
    assert_eq!(add(&mut empty, ForcePush::Attract, endless, 1.0), None);
}

/// Частицы, прочитанные из файла, те же самые, а чужие ручки в них не попадают.
#[test]
fn saved_parts_come_back() {
    let mut own = windy();
    let force = ForceNumber::issued(4711);
    own.add_force(force, ForcePush::Attract, MaskVector::ZERO, 50.0);
    own.remember(secs(1.5));
    *own.picture_mut() = Some(ParticlePicture::Clips(vec![ClipId::from_value(4)]));
    let parts = SimulationParts {
        preset: own.preset(),
        past: PastKeys::restored(own.past().spans().iter().rev().cloned()),
        source: own.source().to_vec(),
        picture: own.picture().cloned(),
        lands_on: own.met(MeetingKind::LandsOn).to_vec(),
        behind: own.met(MeetingKind::GoesBehind).to_vec(),
        forces: own.labelled_forces().collect(),
    };
    let mut values = own.values().clone();
    values.insert(Id::new("unknown").unwrap(), KnobValue::Number(1.0));
    let back = Simulation::restored(&values, own.keyframes().clone(), parts);
    assert_eq!(back, own);
    let empty = Simulation::restored(
        &KnobValues::new(),
        KnobKeyframes::default(),
        SimulationParts::default(),
    );
    assert_eq!(empty, Simulation::default());
}
