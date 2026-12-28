//! Случайные связи: кто за кого держится. Клипов здесь берут немного и всегда одни и те же: две стороны обязаны то и дело
//! замыкать круг, которого ни одна из них не делала.
use super::{
    super::{
        circles::leads,
        music::{embody, led_by_sound},
    },
    *,
};
use crate::{
    editor::{FamilyEdit, PhysicsEdit},
    model::{
        beside::{Beside, Side},
        knowledge::Knowledge,
        matte::{Matte, MatteReading},
        project::{FittedFrames, LaidArea},
    },
};

/// С этого номера последовательности ещё и связывают. Прежние остаются какими были: на них стоят найденные раньше случаи.
pub(super) const FIRST_TYING_SEED: u64 = 10_000_000;
/// Какая доля правок такой последовательности — связи.
const SHARE: usize = 3;
/// Сколько клипов связывают друг с другом.
const CIRCLE_OF_FRIENDS: usize = 3;
/// Сколько видов связей здесь есть.
const KINDS: usize = 12;

/// Связь, если этой последовательности пора связывать. `None` — пусть выпадет обычная правка.
pub(super) fn maybe_tie(dice: &mut Dice, seen: &Project) -> Option<EditorCommand> {
    if !dice.is_tying() || dice.roll(SHARE) > 0 {
        return None;
    }
    let shown = clips_where(seen, |clip| clip.has_picture());
    let friends = &shown[..shown.len().min(CIRCLE_OF_FRIENDS)];
    let (clip, other) = (dice.pick(friends)?, dice.pick(friends)?);
    let family = |edit| Some(EditorCommand::Family(edit));
    let start = seen.clip(clip)?.start();
    match dice.roll(KINDS) {
        0 => family(FamilyEdit::SetParent {
            clip,
            parent: Some(other),
            at: start,
        }),
        1 => family(FamilyEdit::StandBeside {
            clip,
            beside: Some(Beside {
                pieces: vec![other],
                side: dice.pick(&Side::ALL)?,
                gap: 10.0,
            }),
            at: start,
        }),
        2 | 3 => family(FamilyEdit::SetMatte {
            clip,
            matte: Some(Matte::new(other, MatteReading::Shape)),
        }),
        4..=6 => {
            let knob = dice.pick(&[
                StyleParameter::Opacity.into(),
                StyleParameter::Rotation.into(),
                KeyframeParameter::Position,
            ])?;
            leads(knob)(seen, clip, other)
        }
        7 => {
            let plates = clips_where(seen, |clip| clip.shape().is_some());
            let area = LaidArea {
                center: MaskVector::ZERO,
                size: MaskVector::new(200.0, 100.0),
            };
            family(FamilyEdit::Wrap {
                plate: dice.pick(&plates)?,
                titles: vec![other],
                frames: FittedFrames {
                    before: area,
                    after: area,
                },
                at: start,
            })
        }
        8 => Some(match dice.roll(2) {
            0 => embody(clip),
            _ => EditorCommand::EditPhysics {
                clip,
                edit: PhysicsEdit::ToggleName(other),
            },
        }),
        9 => Some(EditorCommand::LeadClipKnob {
            clip,
            parameter: StyleParameter::Rotation.into(),
            lead: led_by_sound(),
        }),
        // Одну графику кладут в другую.
        10 | 11 => {
            let root = seen.seen_from(Place::MAIN, &Knowledge::default()).ok()?;
            let copies = clips_where(&root, |clip| clip.compound().is_some());
            Some(EditorCommand::PasteClipFragment {
                fragment: root.copy_clip_fragment(&[dice.pick(&copies)?]).ok()?,
                at: dice.moment(20.0),
                links: LinkPolicy::IgnoreLinks,
            })
        }
        _ => None,
    }
}

/// Фигура и ещё одна графика: с одной класть друг в друга нечего.
pub(super) fn with_more_to_tie(document: Project) -> Project {
    let mut editor = Viewer::new(document);
    let shape = crate::model::shape::Shape::new(crate::model::shape::ShapeKind::Rectangle);
    let spec = ClipSpec::shape(shape, TimeRange::new(Time::ZERO, seconds(4.0)).unwrap());
    apply_ok(&mut editor, EditorCommand::ConnectClip { spec });
    let titles = clips_where(editor.document(), |clip| clip.text_presentation().is_some());
    let fold = CompoundEdit::Fold {
        clips: vec![titles[0]],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    };
    apply_ok(&mut editor, EditorCommand::Compound(fold));
    editor.confirmed_document().clone()
}
