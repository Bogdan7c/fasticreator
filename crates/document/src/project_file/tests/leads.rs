//! Связи ручек в файле: каждая просьба возвращается без потерь, а потерянная ведущая ничего не ломает.
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        creative::EffectKind,
        ear::{Ear, EarSource},
        effects::BuiltInEffect,
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter, TimeShift},
        lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay},
        mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate},
        project::{ClipSpec, MaskEdit, Project, TrackKind},
        text::TextParameter,
        time::{Time, TimeRange},
    },
    project_file::{read::decode, write::encode},
};
use serde_json::Value;

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Два титра друг над другом; размер первого растёт.
fn pair() -> (Project, [ClipId; 2]) {
    let mut project = Project::new(Default::default());
    let clips = ["leading", "led"].map(|name| {
        let track = project.add_track(TrackKind::Text, name);
        let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let title = ClipSpec::text(name, name, range);
        project.add_clip(track, title).unwrap()
    });
    for (at, value) in [(0.0, 100.0), (4.0, 200.0)] {
        project
            .set_clip_keyframe(clips[0], SCALE, seconds(at), value)
            .unwrap();
    }
    (project, clips)
}

#[test]
fn every_link_survives_the_file() {
    let (mut project, [leading, led]) = pair();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let blur = project.add_clip_effect(led, blur).unwrap();
    let known = project.clip(led).unwrap();
    let blur = known
        .leading_knobs()
        .into_iter()
        .find(|knob| matches!(knob, KeyframeParameter::Effect { effect, .. } if *effect == blur));
    let numbers = LeadScale::Numbers {
        from: [100.0, 200.0],
        to: [80.0, 20.0],
    };
    let after = |knob| LeadSource::Knob {
        pieces: vec![KnobAddress {
            clip: leading,
            knob,
        }],
        delay: TimeShift::between(Time::ZERO, seconds(0.25)),
    };
    let sound = LeadSource::Sound(Ear::new(EarSource::Everything, (20.0, 150.0)));
    let push = LeadScale::Numbers {
        from: [0.0, 1.0],
        to: [0.0, 12.5],
    };
    let mut waiting = Lead::new(after(SCALE), LeadWay::Instead, numbers);
    waiting.is_on = false;
    let place = LeadScale::Place { share: -40.0 };
    let leads = [
        (
            KeyframeParameter::Position,
            Lead::new(after(KeyframeParameter::Position), LeadWay::OnTop, place),
        ),
        (OPACITY, Lead::new(after(SCALE), LeadWay::Instead, numbers)),
        (SCALE, Lead::new(sound, LeadWay::OnTop, push)),
        (KeyframeParameter::Text(TextParameter::Size), waiting),
        (
            blur.unwrap(),
            Lead::new(after(OPACITY), LeadWay::OnTop, push),
        ),
    ];
    let count = leads.len();
    for (parameter, lead) in leads {
        project.lead_clip_knob(led, parameter, Some(lead)).unwrap();
    }
    project.tie_together(&Knowledge::default());
    let mut opened = decode(&encode(&project).unwrap()).unwrap();
    opened.tie_together(&Knowledge::default());
    let [before, after] = [&project, &opened].map(|project| project.clip(led).unwrap());
    let list = |clip: &crate::model::project::Clip| -> Vec<_> {
        let leads = clip.leads();
        leads.map(|(knob, lead)| (knob, lead.clone())).collect()
    };
    assert_eq!(list(before).len(), count);
    assert_eq!(list(before), list(after));
    for (parameter, _) in before.leads() {
        let at = seconds(1.5);
        assert_eq!(
            before.parameter_at(parameter, at),
            after.parameter_at(parameter, at)
        );
    }
}

/// Маску ведут так же, как всё остальное.
#[test]
fn a_led_mask_survives_the_file() {
    let (mut project, [leading, led]) = pair();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let blur = project.add_clip_effect(led, blur).unwrap();
    let template = MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0));
    let owner = MaskOwner::Effect(blur);
    let edit = MaskEdit::Add { owner, template };
    project
        .edit_clip_mask(led, edit, &Knowledge::default())
        .unwrap();
    let mask = project
        .clip(led)
        .unwrap()
        .all_masks()
        .next()
        .unwrap()
        .1
        .id();
    let feather = KeyframeParameter::Mask {
        mask,
        parameter: MaskParameter::Feather,
    };
    let source = KnobAddress {
        clip: leading,
        knob: SCALE,
    };
    let reader = KnobAddress {
        clip: led,
        knob: feather,
    };
    let lead = project.usual_lead(source, reader);
    project.lead_clip_knob(led, feather, lead).unwrap();
    let opened = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(
        opened.clip(led).unwrap().lead(feather),
        project.clip(led).unwrap().lead(feather)
    );
}

fn edited(project: &Project, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut file: Value = serde_json::from_slice(&encode(project).unwrap()).unwrap();
    edit(&mut file);
    serde_json::to_vec(&file).unwrap()
}

/// В файле остался номер клипа, которого нет: ручка живёт со своим значением.
#[test]
fn a_link_to_a_missing_clip_is_forgotten() {
    let (mut project, [leading, led]) = pair();
    let source = KnobAddress {
        clip: leading,
        knob: SCALE,
    };
    let reader = KnobAddress {
        clip: led,
        knob: OPACITY,
    };
    let lead = project.usual_lead(source, reader);
    project.lead_clip_knob(led, OPACITY, lead).unwrap();
    let text = String::from_utf8(edited(&project, |_| {})).unwrap();
    let known = format!("\"clip\":{}", leading.value());
    assert!(text.contains(&known));
    let broken = text.replace(&known, "\"clip\":987654");
    let mut opened = decode(broken.as_bytes()).unwrap();
    opened.tie_together(&Knowledge::default());
    let clip = opened.clip(led).unwrap();
    assert!(clip.lead(OPACITY).is_none() && clip.keyframe_track(OPACITY).is_none());
    assert_eq!(clip.parameter_at(OPACITY, seconds(1.0)), Some(100.0.into()));
}

/// Формула возвращается из файла целиком: со ссылками, зерном и движением, которое было под ней.
#[test]
fn a_formula_survives_the_file_awake_and_baked() {
    let (mut project, [leading, led]) = pair();
    let source = KnobAddress {
        clip: leading,
        knob: SCALE,
    };
    for (knob, text) in [
        (OPACITY, "Scale / 4 + shake(2, 5)"),
        (KeyframeParameter::Position, "value + vec2(Scale, time)"),
    ] {
        let reader = KnobAddress { clip: led, knob };
        let link = project.formula_link(source, &[]).unwrap();
        let formula = project.usual_formula(reader).unwrap();
        let formula = formula.rewritten(text.to_owned(), vec![link]);
        let lead = Lead::by_formula(formula);
        project.lead_clip_knob(led, knob, Some(lead)).unwrap();
    }
    project.tie_together(&Knowledge::default());
    let mut read = decode(&encode(&project).unwrap()).unwrap();
    assert!(read == project);
    // Ведущие находятся при открытии проекта, как после любой правки.
    read.tie_together(&Knowledge::default());
    let at = seconds(2.5);
    let shown = |project: &Project, knob| project.clip(led).unwrap().parameter_at(knob, at);
    assert_eq!(shown(&read, OPACITY), shown(&project, OPACITY));
    assert_ne!(shown(&read, OPACITY), Some(100.0.into()));
    for knob in [OPACITY, KeyframeParameter::Position] {
        project.bake_clip_lead(led, knob).unwrap();
    }
    project.tie_together(&Knowledge::default());
    let read = decode(&encode(&project).unwrap()).unwrap();
    assert!(read == project);
    let lead = read.clip(led).unwrap().lead(OPACITY).unwrap();
    assert!(!lead.is_on && lead.formula().unwrap().before().is_some());
}

/// Формула с ошибкой и формула из будущего проект не портят: ручка держит своё значение, а текст цел.
#[test]
fn a_strange_formula_does_not_stop_the_project() {
    let (mut project, [_, led]) = pair();
    let reader = KnobAddress {
        clip: led,
        knob: OPACITY,
    };
    let formula = project.usual_formula(reader).unwrap();
    let formula = formula.rewritten("40 + time".to_owned(), Vec::new());
    let lead = Lead::by_formula(formula);
    project.lead_clip_knob(led, OPACITY, Some(lead)).unwrap();
    let saved = String::from_utf8(encode(&project).unwrap()).unwrap();
    for (from, to) in [
        ("40 + time", "40 + + nonsense("),
        ("\"language\": 1", "\"language\": 7"),
        ("\"gives\": \"number\"", "\"gives\": \"vector3\""),
    ] {
        assert!(saved.contains(from), "{saved}");
        let read = decode(saved.replace(from, to).as_bytes()).unwrap();
        let clip = read.clip(led).unwrap();
        let formula = clip.lead(OPACITY).unwrap().formula().unwrap();
        assert!(formula.mistake().is_some(), "{to}");
        assert_eq!(clip.parameter_at(OPACITY, seconds(1.0)), Some(100.0.into()));
        // Непонятое сохраняется как было.
        let again = String::from_utf8(encode(&read).unwrap()).unwrap();
        assert!(again.contains(to), "{to}");
    }
}
