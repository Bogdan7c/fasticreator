use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::{EasingPreset, StyleParameter},
    mask::MaskVector,
    project::{ClipSpec, LinkPolicy, TrackKind},
    text::TextEdit,
    time::{Time, TimeRange},
};
use formula::Kind;

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
const ROTATION: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Rotation);
const POSITION: KeyframeParameter = KeyframeParameter::Position;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn at(clip: ClipId, knob: KeyframeParameter) -> KnobAddress {
    KnobAddress { clip, knob }
}

/// Два титра: первый растёт от 100 до 200 % с первой секунды по третью, второй начинается на второй.
struct Scene {
    project: Project,
    first: ClipId,
    second: ClipId,
}

fn scene() -> Scene {
    let mut project = Project::new(Default::default());
    let mut title = |name: &str, from: f64, to: f64| {
        let track = project.add_track(TrackKind::Text, name);
        let range = TimeRange::new(seconds(from), seconds(to)).unwrap();
        project
            .add_clip(track, ClipSpec::text(name, name, range))
            .unwrap()
    };
    let (first, second) = (title("first", 0.0, 8.0), title("second", 2.0, 10.0));
    for (at, value) in [(1.0, 100.0), (3.0, 200.0)] {
        project
            .set_clip_keyframe(first, SCALE, seconds(at), value)
            .unwrap();
    }
    Scene {
        project,
        first,
        second,
    }
}

impl Scene {
    /// Формула на ручке; `links` — ручки, на которые она ссылается, в порядке их имён.
    fn formula(&self, reader: KnobAddress, text: &str, links: &[KnobAddress]) -> LeadFormula {
        let usual = self.project.usual_formula(reader).unwrap();
        let mut known = Vec::new();
        for source in links {
            known.push(self.project.formula_link(*source, &known).unwrap());
        }
        usual.rewritten(text.to_owned(), known)
    }

    fn put(&mut self, reader: KnobAddress, formula: LeadFormula) -> Result<(), ClipOpError> {
        let lead = Some(Lead::by_formula(formula));
        self.project
            .lead_clip_knob(reader.clip, reader.knob, lead)?;
        self.project.tie_together(&Knowledge::default());
        Ok(())
    }

    fn write(&mut self, reader: KnobAddress, text: &str, links: &[KnobAddress]) {
        let formula = self.formula(reader, text, links);
        self.put(reader, formula).unwrap();
    }

    fn value(&self, knob: KnobAddress, moment: f64) -> KnobValue {
        let clip = self.project.clip(knob.clip).unwrap();
        clip.parameter_at(knob.knob, seconds(moment)).unwrap()
    }

    fn number(&self, knob: KnobAddress, moment: f64) -> f32 {
        self.value(knob, moment).number().unwrap()
    }

    fn lead(&self, knob: KnobAddress) -> &Lead {
        let clip = self.project.clip(knob.clip).unwrap();
        clip.lead(knob.knob).unwrap()
    }
}

#[test]
fn a_formula_reads_other_controls_time_and_its_own_value() {
    let mut scene = scene();
    let (source, reader) = (at(scene.first, SCALE), at(scene.second, OPACITY));
    scene.write(reader, "Scale / 4 + time", &[source]);
    // Вторая секунда монтажа — начало второго клипа: размер 150, время формулы — ноль.
    assert_eq!(scene.number(reader, 2.0), 37.5);
    assert_eq!(scene.number(reader, 4.0), 52.0);
    // На полсекунды раньше размер был меньше.
    scene.write(reader, "Scale.at(time - 0.5) / 4", &[source]);
    assert_eq!(scene.number(reader, 2.0), 31.25);
    // Две ручки сразу, и одна из них — своя же другая.
    let own = at(scene.second, SCALE);
    scene.write(reader, "min(Scale, Scale2) / 2", &[source, own]);
    assert_eq!(scene.number(reader, 5.0), 50.0);
    // Предел ручки действует и на формулу.
    scene.write(reader, "value * 100", &[]);
    assert_eq!(scene.number(reader, 5.0), 100.0);
}

#[test]
fn a_place_takes_both_numbers() {
    let mut scene = scene();
    let (leading, led) = (at(scene.first, POSITION), at(scene.second, POSITION));
    let place = KnobValue::from(MaskVector::new(30.0, 40.0));
    scene
        .project
        .edit_animation(scene.first, |clip| {
            clip.set_constant(POSITION, &place);
            Ok(())
        })
        .unwrap();
    scene.write(led, "vec2(-Position.x, Position.y + 10 * time)", &[leading]);
    assert_eq!(scene.value(led, 3.0).numbers(), [-30.0, 50.0]);
    // Число вместо места — ошибка, и ручка её не принимает.
    let wrong = scene.formula(led, "Position.x", &[leading]);
    assert!(wrong.mistake().is_some());
    assert_eq!(scene.put(led, wrong), Err(ClipOpError::FormulaRejected));
    assert_eq!(scene.value(led, 3.0).numbers(), [-30.0, 50.0]);
}

/// Клип переименовали, подвинули и разрезали: формула держится за номер ручки, а не за имя.
#[test]
fn a_formula_survives_everything_that_happens_to_its_source() {
    let mut scene = scene();
    let (source, reader) = (at(scene.first, SCALE), at(scene.second, OPACITY));
    scene.write(reader, "Scale / 4", &[source]);
    let before: Vec<f32> = (20..100)
        .map(|frame| scene.number(reader, f64::from(frame) / 10.0))
        .collect();
    // Имя титра — его слова.
    let renamed = TextEdit::Write("Renamed".to_owned());
    scene
        .project
        .edit_clip_text(scene.first, renamed, &Knowledge::default())
        .unwrap();
    scene
        .project
        .split_clips(&[scene.first], seconds(2.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let after: Vec<f32> = (20..100)
        .map(|frame| scene.number(reader, f64::from(frame) / 10.0))
        .collect();
    for (one, another) in before.iter().zip(&after) {
        assert!((one - another).abs() < 0.05, "{one} и {another}");
    }
    let formula = scene.lead(reader).formula().unwrap();
    assert_eq!(formula.text(), "Scale / 4");
    assert_eq!(formula.links()[0].pieces.len(), 2);
}

/// Источник удалили: картинка осталась ключами, а формула цела и ждёт, пока её свяжут снова.
#[test]
fn a_deleted_source_leaves_the_picture_and_the_text() {
    let mut scene = scene();
    let (source, reader) = (at(scene.first, SCALE), at(scene.second, OPACITY));
    scene.write(reader, "Scale / 4 + value / 10", &[source]);
    let before = scene.number(reader, 2.5);
    scene
        .project
        .delete_clip(scene.first, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    assert!((scene.number(reader, 2.5) - before).abs() < 0.2);
    let lead = scene.lead(reader).clone();
    assert!(!lead.is_on && !lead.decides());
    let formula = lead.formula().unwrap();
    assert_eq!(formula.text(), "Scale / 4 + value / 10");
    assert!(formula.links()[0].pieces.is_empty());
    // Ещё одна правка проекта ничего не меняет и второй раз не запекает.
    let known = scene.project.clone();
    scene.project.tie_together(&Knowledge::default());
    assert!(scene.project == known);
    // Включить её, пока связи нет, нельзя.
    let refused = scene.put(reader, formula.clone());
    assert_eq!(refused, Err(ClipOpError::FormulaRejected));
}

#[test]
fn a_formula_cannot_depend_on_itself() {
    let mut scene = scene();
    let (one, two) = (at(scene.first, OPACITY), at(scene.second, OPACITY));
    let own = scene.formula(one, "Opacity / 2", &[one]);
    assert_eq!(scene.put(one, own), Err(ClipOpError::FormulaRejected));
    scene.write(two, "Opacity / 2", &[one]);
    let circle = scene.formula(one, "Opacity / 2", &[two]);
    assert_eq!(scene.put(one, circle), Err(ClipOpError::FormulaRejected));
    // Ссылка, которой в тексте нет, забыта и никому не мешает.
    let unused = scene.formula(one, "time * 10", &[two]);
    assert!(unused.links().is_empty());
    scene.put(one, unused).unwrap();
}

/// В ключи и обратно: проект возвращается в точности тем же, вместе с ключами под формулой.
#[test]
fn a_baked_formula_comes_back_with_what_was_under_it() {
    let mut scene = scene();
    let source = at(scene.first, SCALE);
    for knob in [ROTATION, POSITION, SCALE] {
        let reader = at(scene.second, knob);
        for (moment, value) in [(2.0, 10.0), (6.0, 50.0)] {
            let value = if knob == POSITION {
                KnobValue::from(MaskVector::new(value, -value))
            } else {
                value.into()
            };
            scene
                .project
                .set_clip_keyframe(scene.second, knob, seconds(moment), value)
                .unwrap();
        }
        let easing = EasingPreset::SmoothBoth.easing();
        scene
            .project
            .set_clip_keyframe_easing(scene.second, knob, seconds(2.0), easing)
            .unwrap();
        let text = if knob == POSITION {
            "value + vec2(Scale, Scale) + shake(2, 20)"
        } else {
            "value + Scale / 10 + shake(2, 5)"
        };
        scene.write(reader, text, &[source]);
        let known = scene.project.clone();
        let moments = || (0..240).map(|frame| 2.0 + f64::from(frame) / 30.0);
        let shown: Vec<KnobValue> = moments()
            .map(|moment| scene.value(reader, moment))
            .collect();

        scene.project.bake_clip_lead(scene.second, knob).unwrap();
        scene.project.tie_together(&Knowledge::default());
        let lead = scene.lead(reader).clone();
        assert!(!lead.is_on);
        let keys = scene
            .project
            .clip(scene.second)
            .unwrap()
            .keyframe_track(knob);
        let count = keys.unwrap().keys().len();
        assert!((3..200).contains(&count), "{knob:?}: ключей {count}");
        for (moment, shown) in moments().zip(&shown) {
            let value = scene.value(reader, moment);
            let parts = value.numbers().iter().zip(shown.numbers());
            for (one, another) in parts {
                assert!(
                    (one - another).abs() < 0.8,
                    "{knob:?} {moment}: {one} и {another}"
                );
            }
        }

        scene.put(reader, lead.formula().unwrap().clone()).unwrap();
        assert!(scene.project == known, "{knob:?}");
        for (moment, shown) in moments().zip(&shown) {
            assert_eq!(scene.value(reader, moment), *shown);
        }
    }
}

/// Ручку с формулой по-прежнему можно крутить, если своё значение в ней участвует.
#[test]
fn dragging_asks_the_formula_for_the_own_value() {
    let mut scene = scene();
    let (source, reader) = (at(scene.first, SCALE), at(scene.second, ROTATION));
    let own_for = |scene: &Scene, shown: f32| {
        let clip = scene.project.clip(scene.second).unwrap();
        let own = clip.own_for_shown(ROTATION, shown.into(), seconds(4.0));
        own.and_then(|own| own.number())
    };
    scene.write(reader, "value * 2 + Scale / 10", &[source]);
    assert!(!scene.lead(reader).decides());
    assert_eq!(own_for(&scene, 60.0), Some(20.0));
    scene.write(reader, "Scale / 10", &[source]);
    assert!(scene.lead(reader).decides());
    assert_eq!(own_for(&scene, 60.0), None);
    // Такое значение формула дать не может: ручка остаётся на месте, а не прыгает.
    scene.write(reader, "min(value, 10)", &[]);
    assert_eq!(own_for(&scene, 60.0), None);
}

#[test]
fn names_of_links_are_plain_words_and_never_repeat() {
    assert_eq!(plain_name("Corner radius"), "CornerRadius");
    assert_eq!(plain_name("Position X"), "PositionX");
    assert_eq!(plain_name("Ім’я гостя"), "ІмЯГостя");
    assert_eq!(plain_name("3D depth"), "Control3DDepth");
    let scene = scene();
    let mut links: Vec<FormulaLink> = Vec::new();
    for clip in [scene.first, scene.second, scene.first] {
        let link = scene.project.formula_link(at(clip, SCALE), &links).unwrap();
        if !links.contains(&link) {
            links.push(link);
        }
    }
    let names: Vec<_> = links.iter().map(|link| link.name.as_str()).collect();
    assert_eq!(names, ["Scale", "Scale2"]);
}

#[test]
fn copies_shake_like_the_original_and_follow_copies() {
    let mut scene = scene();
    let (source, reader) = (at(scene.first, SCALE), at(scene.second, ROTATION));
    scene.write(reader, "Scale / 10 + shake(3, 20)", &[source]);
    let both = [scene.first, scene.second];
    let fragment = scene.project.copy_clip_fragment(&both).unwrap();
    let pasted = scene
        .project
        .paste_clip_fragment(&fragment, seconds(20.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    scene.project.tie_together(&Knowledge::default());
    let copy = pasted.iter().find(|id| {
        let clip = scene.project.clip(**id).unwrap();
        clip.lead(ROTATION).is_some()
    });
    let copy = at(*copy.unwrap(), ROTATION);
    let link = &scene.lead(copy).formula().unwrap().links()[0];
    assert!(pasted.contains(&link.pieces[0].clip));
    for moment in [2.0, 3.3, 7.1] {
        assert_eq!(
            scene.number(copy, moment + 20.0),
            scene.number(reader, moment)
        );
    }
}

/// У двух ручек с одинаковым дрожанием линии разные, а у одной и той же — всегда прежняя.
#[test]
fn every_control_shakes_in_its_own_way() {
    let scene = scene();
    let seed = |knob| scene.project.usual_formula(knob).unwrap().seed();
    let one = at(scene.first, ROTATION);
    assert_eq!(seed(one), seed(one));
    assert_ne!(seed(one), seed(at(scene.first, SCALE)));
    assert_ne!(seed(one), seed(at(scene.second, ROTATION)));
    assert_eq!(
        scene.project.usual_formula(one).unwrap().gives(),
        Kind::Number
    );
}
