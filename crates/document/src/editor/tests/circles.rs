//! Круги, которых ни одна из сторон не делала: один привязал первое ко второму, другой — второе к первому. Порознь верно и то
//! и другое, а вместе либо спорят, и спор называет обоих, либо сходятся, и тогда обе связи на месте. Молча не снимается ничего.
use super::{
    merging::{assert_nothing_is_lost, edited},
    music::{embody, inserted, led_by_sound, note, place as play},
    *,
};
use crate::{
    editor::{CopiesEdit, FamilyEdit, PhysicsEdit},
    model::{
        beside::{Beside, Side},
        difference::DocumentObject,
        keyframe::{KeyframeParameter, StyleParameter},
        knowledge::Knowledge,
        lead::KnobAddress,
        matte::{Matte, MatteReading},
        performance::{Hits, Repeats},
        project::{
            Clip, Dispute, GapPolicy, LinkPolicy, NewPlay, PerformanceEdit, Place, Reason, Rule,
            SequenceId, Sides,
        },
        shape::{Shape, ShapeKind},
    },
};

/// Чем клип держится за другой.
type Tie = fn(&Project, ClipId, ClipId) -> EditorCommand;

/// Плашки, титры и тела: такие клипы держатся друг за друга любым способом.
struct Pair {
    document: Project,
    clips: [ClipId; 2],
}

fn shapes() -> Pair {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let clips = [0.0, 1.0].map(|_| {
        let shape = Shape::new(ShapeKind::Rectangle);
        let spec = ClipSpec::shape(shape, range(0.0, 4.0));
        inserted(&apply_ok(&mut editor, EditorCommand::ConnectClip { spec }))
    });
    for clip in clips {
        let copies = CopiesEdit::Add(Box::default());
        apply_ok(
            &mut editor,
            EditorCommand::EditCopies { clip, edit: copies },
        );
    }
    Pair {
        document: editor.confirmed_document().clone(),
        clips,
    }
}

/// Ручка одного клипа ведёт такую же у другого. `None` — такой ведущей там нет.
pub(super) fn leads(
    parameter: KeyframeParameter,
) -> impl Fn(&Project, ClipId, ClipId) -> Option<EditorCommand> {
    move |document, clip, from| {
        let [source, reader] = [from, clip].map(|clip| KnobAddress {
            clip,
            knob: parameter,
        });
        let lead = document.usual_lead(source, reader)?;
        Some(EditorCommand::LeadClipKnob {
            clip,
            parameter,
            lead: Some(Box::new(lead)),
        })
    }
}

/// Связи, которые по кругу не ходят: одно ждёт другого.
const WAITS: [(&str, Tie); 5] = [
    ("родитель", |_, clip, parent| {
        EditorCommand::Family(FamilyEdit::SetParent {
            clip,
            parent: Some(parent),
            at: Time::ZERO,
        })
    }),
    ("сосед", |_, clip, neighbour| {
        EditorCommand::Family(FamilyEdit::StandBeside {
            clip,
            beside: Some(Beside {
                pieces: vec![neighbour],
                side: Side::ALL[0],
                gap: 10.0,
            }),
            at: Time::ZERO,
        })
    }),
    ("маска", |_, clip, source| {
        EditorCommand::Family(FamilyEdit::SetMatte {
            clip,
            matte: Some(Matte::new(source, MatteReading::Shape)),
        })
    }),
    ("ручка", |document, clip, from| {
        leads(StyleParameter::Opacity.into())(document, clip, from).unwrap()
    }),
    ("место", |document, clip, from| {
        leads(KeyframeParameter::Position)(document, clip, from).unwrap()
    }),
];

/// Связи, которые вправе идти и туда и обратно.
const FREE: [(&str, Tie); 2] = [
    ("путь копий", |_, clip, guide| {
        EditorCommand::EditCopies {
            clip,
            edit: CopiesEdit::Guide(guide),
        }
    }),
    (
        "тело не задевает тело",
        |_, clip, other| EditorCommand::EditPhysics {
            clip,
            edit: PhysicsEdit::ToggleName(other),
        },
    ),
];

fn merged(
    base: &Project,
    [ours, theirs]: [&Project; 2],
    told: &str,
) -> Result<Project, Vec<Dispute>> {
    let sides = Sides { base, ours, theirs };
    let knowledge = Knowledge::default();
    let met = sides.merge(&knowledge);
    let swapped = sides.swapped().merge(&knowledge);
    assert_eq!(
        met.is_ok(),
        swapped.is_ok(),
        "{told}: спор зависит от порядка"
    );
    if let Ok(met) = &met {
        assert_nothing_is_lost(met, sides, told);
    }
    met
}

fn assert_named(disputes: &[Dispute], clips: [ClipId; 2], told: &str) {
    let circle = Reason::Broken(Rule::TieCircle);
    let found = disputes.iter().find(|one| one.reason == circle);
    let found = found.unwrap_or_else(|| panic!("{told}: {disputes:?}"));
    let mut named = [found.ours.object, found.theirs.object];
    named.sort_unstable();
    assert_eq!(named, clips.map(DocumentObject::Clip), "{told}");
}

/// Каждый вид связи против каждого: круг одного вида — спор, а разные либо спорят, либо сходятся без потерь.
#[test]
fn two_ties_that_close_a_circle_are_never_dropped() {
    let Pair { document, clips } = shapes();
    let [one, other] = clips;
    let mut disputed = 0;
    for (name, tie) in WAITS {
        for (back, tie_back) in WAITS {
            let told = format!("{name} и {back}");
            let ours = edited(&document, Place::MAIN, tie(&document, one, other)).unwrap();
            let theirs = edited(&document, Place::MAIN, tie_back(&document, other, one)).unwrap();
            match merged(&document, [&ours, &theirs], &told) {
                Err(disputes) => {
                    assert_named(&disputes, clips, &told);
                    disputed += 1;
                }
                Ok(_) => assert_ne!(name, back, "{told}: круг должен быть спором"),
            }
        }
    }
    assert!(disputed > WAITS.len(), "{disputed}");
}

/// Круг из трёх: третью связь положили раньше, и в споре названы двое, которые его замкнули.
#[test]
fn a_circle_of_three_names_those_who_closed_it() {
    let Pair { document, clips } = shapes();
    let mut editor = Viewer::new(document);
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Ellipse), range(0.0, 4.0));
    let third = inserted(&apply_ok(&mut editor, EditorCommand::ConnectClip { spec }));
    let [one, two] = clips;
    for (name, tie) in WAITS {
        let mut editor = Viewer::new(editor.confirmed_document().clone());
        let known = editor.confirmed_document().clone();
        apply_ok(&mut editor, tie(&known, two, third));
        let base = editor.confirmed_document().clone();
        let ours = edited(&base, Place::MAIN, tie(&base, one, two)).unwrap();
        let theirs = edited(&base, Place::MAIN, tie(&base, third, one)).unwrap();
        let disputes = merged(&base, [&ours, &theirs], name).unwrap_err();
        assert_named(&disputes, [one, third], name);
    }
}

/// Один привязал клип к другому, а другой тем временем этот второй убрал. В своей правке связь стала бы ключами или снялась, а
/// здесь об этом никто не просил: спор, и в нём оба клипа.
#[test]
fn a_tie_to_a_clip_somebody_removed_is_disputed() {
    let Pair { document, clips } = shapes();
    let [reader, leader] = clips;
    let delete = EditorCommand::DeleteClips {
        clips: vec![leader],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    let without = edited(&document, Place::MAIN, delete).unwrap();
    for (name, tie) in WAITS {
        let tied = edited(&document, Place::MAIN, tie(&document, reader, leader)).unwrap();
        let disputes = merged(&document, [&tied, &without], name).unwrap_err();
        let named: Vec<_> = disputes
            .iter()
            .flat_map(|one| [one.ours.object, one.theirs.object])
            .collect();
        assert!(
            named.contains(&DocumentObject::Clip(leader)),
            "{name}: {disputes:?}"
        );
        assert!(
            named.contains(&DocumentObject::Clip(reader)),
            "{name}: {disputes:?}"
        );
    }
}

/// Связь туда и обратно, которая кругом не бывает: обе на месте и после слияния, и после файла.
#[test]
fn ties_that_may_go_both_ways_stay() {
    let Pair { document, clips } = shapes();
    let [one, other] = clips;
    let mut editor = Viewer::new(document);
    let (name, tie) = FREE[0];
    let known = editor.confirmed_document().clone();
    let there = edited(&known, Place::MAIN, tie(&known, one, other)).unwrap();
    let back = edited(&known, Place::MAIN, tie(&known, other, one)).unwrap();
    let met = merged(&known, [&there, &back], name).unwrap();
    // Размноженная картинка — не одно тело: копии фигурам больше не нужны.
    for clip in clips {
        let edit = CopiesEdit::Remove;
        apply_ok(&mut editor, EditorCommand::EditCopies { clip, edit });
    }
    let guides = clips.map(|clip| met.clip(clip).unwrap().copies().unwrap().guide().to_vec());
    assert_eq!(guides, [vec![other], vec![one]]);

    for clip in clips {
        apply_ok(&mut editor, embody(clip));
    }
    let known = editor.confirmed_document().clone();
    let (name, tie) = FREE[1];
    let there = edited(&known, Place::MAIN, tie(&known, one, other)).unwrap();
    let back = edited(&known, Place::MAIN, tie(&known, other, one)).unwrap();
    let met = merged(&known, [&there, &back], name).unwrap();
    let named = clips.map(|clip| met.clip(clip).unwrap().physics().unwrap().named().to_vec());
    assert_eq!(named, [vec![other], vec![one]]);
}

/// Одну графику положили в другую, а другую — в первую. Документ, который показывал бы сам себя, не выходит, и слияние не
/// зависает.
#[test]
fn two_graphics_never_end_up_inside_each_other() {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let mut known: Vec<ClipId> = Vec::new();
    let copies = ["One", "Other"].map(|words| {
        // Между титрами внутри есть место: чужая копия встаёт туда, и длина графики от этого не меняется.
        let titles = [range(0.0, 2.0), range(6.0, 8.0)].map(|timeline| {
            let spec = ClipSpec::text(words, words, timeline);
            inserted(&apply_ok(&mut editor, EditorCommand::ConnectClip { spec }))
        });
        let fold = EditorCommand::Compound(CompoundEdit::Fold {
            clips: titles.to_vec(),
            links: LinkPolicy::IgnoreLinks,
            center: None,
        });
        apply_ok(&mut editor, fold);
        let clips = editor
            .document()
            .tracks()
            .iter()
            .flat_map(|own| own.clips());
        let copies = clips.filter(|clip| clip.compound().is_some());
        let copy = copies.map(Clip::id).find(|copy| !known.contains(copy));
        known.extend(copy);
        let trim = EditorCommand::TrimClip {
            clip: copy.unwrap(),
            edge: ClipEdge::End,
            at: seconds(2.0),
        };
        apply_ok(&mut editor, trim);
        copy.unwrap()
    });
    let base = editor.confirmed_document().clone();
    let [one, other] = copies.map(|copy| base.clip(copy).unwrap().compound().unwrap());
    let into = |copy: ClipId, graphic| {
        let paste = EditorCommand::PasteClipFragment {
            fragment: base.copy_clip_fragment(&[copy]).unwrap(),
            at: seconds(3.0),
            links: LinkPolicy::IgnoreLinks,
        };
        edited(&base, Place::of(SequenceId::Compound(graphic)), paste).unwrap()
    };
    let (ours, theirs) = (into(copies[0], other), into(copies[1], one));
    let disputes = merged(&base, [&ours, &theirs], "графика").unwrap_err();
    let nested = Reason::Broken(Rule::CompoundInItself);
    assert!(
        disputes.iter().any(|one| one.reason == nested),
        "{disputes:?}"
    );
}

/// Барабан бьёт на удар ящика, а ящик крутится под барабан: круг через звук и физику.
#[test]
fn a_circle_through_sound_and_physics_is_disputed() {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let spec = ClipSpec::text("Crate", "Crate", range(0.0, 4.0));
    let crate_ = inserted(&apply_ok(&mut editor, EditorCommand::ConnectClip { spec }));
    apply_ok(&mut editor, embody(crate_));
    let notes = NewPlay::Notes {
        notes: vec![note(0, 60.0)],
        length: None,
        repeats: Repeats::Round,
    };
    apply_ok(&mut editor, play("drum", range(0.0, 4.0), notes));
    let base = editor.confirmed_document().clone();
    let clips = base.tracks().iter().flat_map(|own| own.clips());
    let mut drums = clips.filter(|clip| clip.performance().is_some());
    let under_hits = EditorCommand::EditPerformance {
        clip: drums.next().unwrap().id(),
        edit: PerformanceEdit::PlayHits(Hits::of(vec![crate_])),
    };
    let under_sound = EditorCommand::LeadClipKnob {
        clip: crate_,
        parameter: StyleParameter::Rotation.into(),
        lead: led_by_sound(),
    };
    let ours = edited(&base, Place::MAIN, under_hits).unwrap();
    let theirs = edited(&base, Place::MAIN, under_sound).unwrap();
    let disputes = merged(&base, [&ours, &theirs], "звук").unwrap_err();
    let circle = Reason::Broken(Rule::TieCircle);
    assert!(
        disputes.iter().any(|one| one.reason == circle),
        "{disputes:?}"
    );
}
