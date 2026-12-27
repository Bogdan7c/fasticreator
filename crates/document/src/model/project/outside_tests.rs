use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::KeyframeParameter,
    lead::KnobAddress,
    project::{ClipSpec, Dressing, LinkPolicy, TrackKind},
    shape::{Shape, ShapeKind, ShapeKnob},
    time::TimeRange,
};
use property::KnobValue;

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
const POSITION: KeyframeParameter = KeyframeParameter::Position;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn words(text: &str) -> OutsideValue {
    OutsideValue::Words(text.to_owned())
}

fn number(value: f32) -> OutsideValue {
    OutsideValue::Knob(KnobValue::Number(value))
}

/// Плашка с именем и должностью, и две её копии на таймлайне.
struct Plates {
    project: Project,
    compound: CompoundId,
    /// Плашка, имя и должность внутри.
    parts: [ClipId; 3],
    copies: [ClipId; 2],
}

impl Plates {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let span = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
        // Должность заведена раньше имени, но стоит ниже него.
        let mut put = |spec: ClipSpec, y: f32| {
            let track = project.add_track(TrackKind::Text, "");
            let clip = project.add_clip(track, spec).unwrap();
            project
                .set_clip_keyframe(clip, POSITION, Time::ZERO, KnobValue::Vector2([0.0, y]))
                .unwrap();
            clip
        };
        let plate = put(ClipSpec::shape(Shape::new(ShapeKind::Star), span), 0.0);
        let role = put(ClipSpec::text("Title", "Job title", span), 60.0);
        let name = put(ClipSpec::text("Title", "Name\nsurname", span), -60.0);
        let folded = project
            .fold_into_compound(
                &[plate, role, name],
                LinkPolicy::PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap();
        let first = folded.clips[0];
        project.tie_together(&Knowledge::default());
        let copied = project.copy_clip_fragment(&[first]).unwrap();
        let second = project
            .paste_clip_fragment(&copied, secs(5.0), LinkPolicy::PreserveLinks)
            .unwrap()[0];
        project.tie_together(&Knowledge::default());
        Self {
            project,
            compound: folded.compound,
            parts: [plate, name, role],
            copies: [first, second],
        }
    }

    /// Правка списка или копии вместе с тем, что редактор делает после любой команды.
    fn list(&mut self, edit: OutsideListEdit) {
        self.project.edit_outside_list(self.compound, edit).unwrap();
        self.project.tie_together(&Knowledge::default());
    }

    fn edit(&mut self, copy: usize, edit: OutsideEdit) {
        self.project.edit_outside(self.copies[copy], edit).unwrap();
        self.project.tie_together(&Knowledge::default());
    }

    fn put(&mut self, copy: usize, id: Id, value: OutsideValue) {
        self.edit(copy, OutsideEdit::Put(vec![(id, value)]));
    }

    fn inside<R>(&mut self, edit: impl FnOnce(&mut Project) -> R) -> R {
        let inside = SequenceId::Compound(self.compound);
        let done = self.project.in_sequence(inside, edit).unwrap();
        self.project.tie_together(&Knowledge::default());
        done
    }

    fn names(&self) -> Vec<String> {
        let face = self.project.face_of(self.compound).iter();
        face.map(|knob| knob.name.clone()).collect()
    }

    fn id(&self, place: usize) -> Id {
        self.project.face_of(self.compound)[place].id
    }

    fn choices(&self, copy: usize) -> &OutsideChoices {
        self.project
            .clip(self.copies[copy])
            .unwrap()
            .outside()
            .unwrap()
    }

    /// Содержимое копии в момент `at` от её начала.
    fn dressed(&self, copy: usize, at: f64) -> Project {
        let changes = self.choices(copy).changes_at(secs(at));
        self.project
            .stage_of(self.compound)
            .unwrap()
            .dressed(&changes, None)
    }

    fn texts(&self, copy: usize) -> Vec<String> {
        let shown = self.dressed(copy, 0.0);
        let text = |clip| match shown.clip(clip).unwrap().content() {
            ClipContent::Text { text } => text.clone(),
            _ => panic!("здесь титр"),
        };
        self.parts[1..].iter().map(|clip| text(*clip)).collect()
    }

    fn show(&mut self, part: usize, parameter: KeyframeParameter) -> Id {
        let what = OutsideWhat::Knob(parameter);
        let clip = self.parts[part];
        self.list(OutsideListEdit::Show(Socket { clip, what }));
        self.project.face_of(self.compound).last().unwrap().id
    }

    fn number_of(&self, copy: usize, part: usize, knob: KeyframeParameter, at: f64) -> f32 {
        let shown = self.dressed(copy, at);
        let clip = shown.clip(self.parts[part]).unwrap();
        clip.parameter_at(knob, secs(at)).unwrap().number().unwrap()
    }
}

/// Тексты выносятся сами, в том порядке, в каком их читают, и у каждой копии они свои.
#[test]
fn every_copy_carries_its_own_words() {
    let mut plates = Plates::new();
    assert_eq!(plates.names(), ["Name", "Job title"]);
    let (name, role) = (plates.id(0), plates.id(1));
    plates.put(0, name, words("Anna"));
    plates.put(1, name, words("Boris"));
    plates.put(1, role, words("Pilot"));
    assert_eq!(plates.texts(0), ["Anna", "Job title"]);
    assert_eq!(plates.texts(1), ["Boris", "Pilot"]);
    // Внутри всё по-прежнему, и нетронутое следует за правкой внутри.
    let role_clip = plates.parts[2];
    plates.inside(|project| {
        project
            .edit_clip_text(
                role_clip,
                TextEdit::Write("Role".into()),
                &Knowledge::default(),
            )
            .unwrap()
    });
    assert_eq!(plates.texts(0), ["Anna", "Role"]);
    assert_eq!(plates.texts(1), ["Boris", "Pilot"]);
}

/// То же значение, что внутри, изменением не считается, а сброс возвращает к нему.
#[test]
fn a_change_is_counted_and_taken_back() {
    let mut plates = Plates::new();
    let (name, role) = (plates.id(0), plates.id(1));
    plates.put(0, name, words("Anna"));
    plates.put(0, role, words("Pilot"));
    assert_eq!(plates.choices(0).changed(), 2);
    assert_eq!(plates.choices(1).changed(), 0);
    plates.put(0, role, words("Job title"));
    assert!(!plates.choices(0).is_changed(role));
    plates.edit(0, OutsideEdit::Reset(name));
    assert_eq!(plates.choices(0).words_of(name), Some("Name\nsurname"));
    plates.put(0, name, words("Anna"));
    plates.edit(0, OutsideEdit::ResetAll);
    assert!(plates.choices(0).is_empty());
    let clip = plates.project.clip(plates.copies[0]).unwrap();
    assert_eq!(clip.dressing(), None);
}

/// Вынесенная ручка фигуры стоит в копии по-своему и движется своими ключами по часам снаружи.
#[test]
fn a_knob_shown_outside_moves_by_its_own_keys() {
    let mut plates = Plates::new();
    let opacity = plates.show(0, OPACITY);
    assert_eq!(plates.names()[2], "Opacity (Star)");
    plates.put(0, opacity, number(40.0));
    assert_eq!(plates.number_of(0, 0, OPACITY, 0.0), 40.0);
    assert_eq!(plates.number_of(1, 0, OPACITY, 0.0), 100.0);
    let second = plates.copies[1];
    for (at, value) in [(0.0, 0.0), (2.0, 80.0)] {
        plates
            .project
            .set_clip_keyframe(second, KeyframeParameter::Outside(opacity), secs(at), value)
            .unwrap();
    }
    plates.project.tie_together(&Knowledge::default());
    assert_eq!(plates.number_of(1, 0, OPACITY, 1.0), 40.0);
    assert_eq!(plates.number_of(1, 0, OPACITY, 3.0), 80.0);
    let dressing = |copy: usize| {
        let clip = plates.project.clip(plates.copies[copy]).unwrap();
        clip.dressing()
    };
    assert_eq!(dressing(0), Some(Dressing::Still));
    assert_eq!(dressing(1), Some(Dressing::Moving));
}

/// Значение снаружи главнее движения внутри: ключи ручки в этой копии молчат.
#[test]
fn an_outside_value_replaces_the_keys_inside() {
    let mut plates = Plates::new();
    let plate = plates.parts[0];
    plates.inside(|project| {
        for (at, value) in [(0.0, 10.0), (4.0, 90.0)] {
            project
                .set_clip_keyframe(plate, OPACITY, secs(at), value)
                .unwrap();
        }
    });
    let opacity = plates.show(0, OPACITY);
    plates.put(0, opacity, number(55.0));
    assert_eq!(plates.number_of(0, 0, OPACITY, 2.0), 55.0);
    assert_eq!(plates.number_of(1, 0, OPACITY, 2.0), 50.0);
}

/// Ручка, которую внутри ведёт вынесенная, идёт за значением снаружи.
#[test]
fn a_follower_inside_obeys_the_value_outside() {
    let mut plates = Plates::new();
    let [plate, name, _] = plates.parts;
    let [source, reader] = [plate, name].map(|clip| KnobAddress {
        clip,
        knob: OPACITY,
    });
    plates.inside(|project| {
        let lead = project.usual_lead(source, reader).unwrap();
        project
            .lead_clip_knob(reader.clip, reader.knob, Some(lead))
            .unwrap()
    });
    let opacity = plates.show(0, OPACITY);
    plates.put(0, opacity, number(30.0));
    let [mine, other] = [0, 1].map(|copy| plates.number_of(copy, 1, OPACITY, 0.0));
    assert!(
        mine < other,
        "ведомая не заметила значения снаружи: {mine} и {other}"
    );
}

/// Снаружи видно то значение ведомой ручки, которое ведущая отдала ей этой же правкой, а не прошлой.
#[test]
fn a_led_knob_is_shown_outside_as_it_became() {
    let mut plates = Plates::new();
    let [plate, name, _] = plates.parts;
    let [source, reader] = [plate, name].map(|clip| KnobAddress {
        clip,
        knob: OPACITY,
    });
    plates.inside(|project| {
        let lead = project.usual_lead(source, reader).unwrap();
        project
            .lead_clip_knob(reader.clip, reader.knob, Some(lead))
            .unwrap()
    });
    let led = plates.show(1, OPACITY);
    for value in [40.0, 70.0] {
        plates.inside(|project| {
            let mut style = project.clip(plate).unwrap().style().clone();
            style.opacity = value;
            project
                .set_clip_style(plate, style, &Knowledge::default())
                .unwrap()
        });
        let face = plates.project.face_of(plates.compound);
        let shown = face.iter().find(|knob| knob.id == led).unwrap();
        let sequence = SequenceId::Compound(plates.compound);
        let clip = plates.project.clip_in(sequence, name).unwrap();
        let inside = clip.parameter_at(OPACITY, clip.start()).unwrap();
        assert!((inside.number().unwrap() - value).abs() < 0.001);
        assert_eq!(shown.home, OutsideValue::Knob(inside));
    }
}

/// Спрятанный текст сам не возвращается, а вынесенный снова находит прежние значения копий.
#[test]
fn a_hidden_text_stays_hidden_and_comes_back_with_its_values() {
    let mut plates = Plates::new();
    let name = plates.id(0);
    plates.put(0, name, words("Anna"));
    plates.list(OutsideListEdit::Hide(name));
    assert_eq!(plates.names(), ["Job title"]);
    assert_eq!(plates.texts(0), ["Name\nsurname", "Job title"]);
    assert_eq!(plates.choices(0).changed(), 0);
    let clip = plates.parts[1];
    plates.list(OutsideListEdit::Show(Socket {
        clip,
        what: OutsideWhat::Words,
    }));
    assert_eq!(plates.names(), ["Job title", "Name"]);
    assert_eq!(plates.texts(0), ["Anna", "Job title"]);
}

#[test]
fn knobs_are_renamed_and_reordered() {
    let mut plates = Plates::new();
    let (name, role) = (plates.id(0), plates.id(1));
    let opacity = plates.show(0, OPACITY);
    let rename = |id, name: &str| OutsideListEdit::Rename {
        id,
        name: name.to_owned(),
    };
    plates.list(rename(name, " Who "));
    plates.list(OutsideListEdit::Move {
        id: opacity,
        before: 0,
    });
    assert_eq!(plates.names(), ["Opacity (Star)", "Who", "Job title"]);
    // Место считают среди видимых: спрятанная ручка его не занимает.
    plates.list(OutsideListEdit::Hide(name));
    plates.list(OutsideListEdit::Move {
        id: opacity,
        before: 2,
    });
    assert_eq!(plates.names(), ["Job title", "Opacity (Star)"]);
    // Перенос на своё же место ничего не меняет.
    let same = OutsideListEdit::Move {
        id: opacity,
        before: 1,
    };
    let kept = plates.project.edit_outside_list(plates.compound, same);
    assert_eq!(kept, Ok(EditOutcome::Unchanged));
    plates.list(rename(role, "  "));
    assert_eq!(plates.names()[0], "Job title");
}

/// Разрез внутри оставляет одну ручку на обе части.
#[test]
fn a_cut_inside_keeps_one_knob_for_both_parts() {
    let mut plates = Plates::new();
    let (id, name) = (plates.id(0), plates.parts[1]);
    plates.put(0, id, words("Anna"));
    let right = plates.inside(|project| project.split_clip(name, secs(2.0)).unwrap());
    assert_eq!(plates.names(), ["Name", "Job title"]);
    let shown = plates.dressed(0, 0.0);
    for part in [name, right] {
        let clip = shown.clip(part).unwrap();
        assert_eq!(
            clip.content(),
            &ClipContent::Text {
                text: "Anna".into()
            }
        );
    }
    // Осталась одна часть — осталась и ручка; ушла последняя — ушли и значения.
    plates.inside(|project| project.delete_clip(name, &Knowledge::default()).unwrap());
    assert_eq!(plates.choices(0).words_of(id), Some("Anna"));
    plates.inside(|project| project.delete_clip(right, &Knowledge::default()).unwrap());
    assert_eq!(plates.names(), ["Job title"]);
    assert!(plates.choices(0).is_empty());
}

/// Независимая копия уносит свои значения с собой.
#[test]
fn an_independent_copy_keeps_its_values() {
    let mut plates = Plates::new();
    let (id, clip) = (plates.id(0), plates.copies[1]);
    plates.put(1, id, words("Boris"));
    plates.project.make_compound_independent(clip).unwrap();
    plates.project.tie_together(&Knowledge::default());
    let clip = plates.project.clip(clip).unwrap();
    let own = clip.compound().unwrap();
    assert_ne!(own, plates.compound);
    let outside = clip.outside().unwrap();
    assert_eq!(outside.words_of(id), Some("Boris"));
    let stage = plates.project.stage_of(own).unwrap();
    let shown = stage.dressed(&outside.changes_at(Time::ZERO), None);
    let mut clips = shown.tracks().iter().flat_map(|track| track.clips());
    let boris = ClipContent::Text {
        text: "Boris".into(),
    };
    assert!(clips.any(|clip| clip.content() == &boris));
    assert_eq!(plates.names(), ["Name", "Job title"]);
}

/// Развёрнутая копия остаётся со своими словами.
#[test]
fn an_unfolded_copy_keeps_its_values() {
    let mut plates = Plates::new();
    let id = plates.id(0);
    plates.put(0, id, words("Anna"));
    let unfolded = plates
        .project
        .unfold_compounds(
            &[plates.copies[0]],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let anna = ClipContent::Text {
        text: "Anna".into(),
    };
    let mut clips = unfolded.clips.iter();
    assert!(clips.any(|clip| plates.project.clip(*clip).unwrap().content() == &anna));
}

/// Тексты вложенной графики видны и у внешней, и до самой глубины доходит значение снаружи.
#[test]
fn words_of_a_nested_graphic_reach_the_outer_one() {
    let mut plates = Plates::new();
    let folded = plates
        .project
        .fold_into_compound(
            &plates.copies,
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    plates.project.tie_together(&Knowledge::default());
    let face = plates.project.face_of(folded.compound);
    let names: Vec<_> = face.iter().map(|knob| knob.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Name (Graphic 1)",
            "Job title (Graphic 1)",
            "Name (Graphic 1)",
            "Job title (Graphic 1)"
        ]
    );
    let (id, outer) = (face[2].id, folded.clips[0]);
    plates
        .project
        .edit_outside(outer, OutsideEdit::Put(vec![(id, words("Vera"))]))
        .unwrap();
    let outside = plates.project.clip(outer).unwrap().outside().unwrap();
    let stage = plates.project.stage_of(folded.compound).unwrap();
    let shown = stage.dressed(&outside.changes_at(Time::ZERO), None);
    let inner = |copy: usize| {
        let clip = shown.clip(plates.copies[copy]).unwrap();
        let outside = clip.outside().unwrap();
        outside.words_of(outside.face()[0].id).unwrap().to_owned()
    };
    assert_eq!([inner(0), inner(1)], ["Name\nsurname", "Vera"]);
}

/// Чего нет или чему снаружи не место, то наружу не попадает, и документ от отказа не меняется.
#[test]
fn what_cannot_be_shown_is_refused() {
    let mut plates = Plates::new();
    let before = plates.project.clone();
    let clip = plates.parts[0];
    let volume = OutsideWhat::Knob(KeyframeParameter::Style(StyleParameter::Volume));
    for what in [OutsideWhat::Words, OutsideWhat::Picture, volume] {
        let show = OutsideListEdit::Show(Socket { clip, what });
        let refused = plates.project.edit_outside_list(plates.compound, show);
        assert_eq!(refused, Err(ClipOpError::OutsideKnobNotFound), "{what:?}");
    }
    let stranger = ShapeKnob::FillColor.id();
    let put = OutsideEdit::Put(vec![(stranger, number(1.0))]);
    assert_eq!(
        plates.project.edit_outside(plates.copies[0], put),
        Err(ClipOpError::OutsideKnobNotFound)
    );
    assert_eq!(
        plates.project.edit_outside(clip, OutsideEdit::ResetAll),
        Err(ClipOpError::ClipNotFound)
    );
    // Число в текст не ложится, а лишнее ручка обрезает по своим пределам.
    let id = plates.id(0);
    let put = OutsideEdit::Put(vec![(id, number(1.0))]);
    assert_eq!(
        plates.project.edit_outside(plates.copies[0], put),
        Ok(EditOutcome::Unchanged)
    );
    assert!(plates.project == before);
    let opacity = plates.show(0, OPACITY);
    plates.put(0, opacity, number(900.0));
    assert_eq!(plates.number_of(0, 0, OPACITY, 0.0), 100.0);
}
