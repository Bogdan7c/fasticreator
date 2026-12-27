//! Правки, которые перестраивают монтаж: сворачивают, режут, копируют и ведут место клипа иначе. Чаще всего чужая работа
//! терялась именно в них.
use super::*;
use crate::{
    editor::PhysicsEdit,
    model::{
        clip_style::StyleEdit,
        creative::FolderContent,
        keyframe::{Bend, RepeatWay, TimeShift},
        mask::{MaskObject, MaskOwner, ObjectEdge},
        physics::{Physics, PhysicsRole},
        project::{ClipFades, CutPlace, PlaceAxes, ShareTarget},
        sound_care::VoiceCare,
    },
};

/// Сколько видов правок здесь есть.
pub(super) const SIDES: usize = 26;

pub(super) fn random_rebuilding(
    dice: &mut Dice,
    seen: &Project,
    (clip, known): (ClipId, &Clip),
) -> Option<EditorCommand> {
    let links = dice.pick(&[LinkPolicy::PreserveLinks, LinkPolicy::IgnoreLinks])?;
    let gap = dice.pick(&[GapPolicy::Keep, GapPolicy::CloseOnMainTrack])?;
    let at = dice.moment(known.duration().as_secs_f64());
    let shown_at = Time::from_ticks(known.start().ticks() + at.ticks());
    let others = clips_where(seen, |_| true);
    Some(match dice.roll(SIDES) {
        0..=2 => {
            let clips = [clip, dice.pick(&others)?];
            let clips = clips[..=dice.roll(2)].to_vec();
            EditorCommand::Compound(CompoundEdit::Fold {
                clips,
                links,
                center: None,
            })
        }
        3 => {
            let folded = clips_where(seen, |clip| clip.compound().is_some());
            let clip = dice.pick(&folded)?;
            EditorCommand::Compound(match dice.roll(2) {
                0 => CompoundEdit::BreakApart {
                    clips: vec![clip],
                    links,
                },
                _ => CompoundEdit::MakeIndependent { clip },
            })
        }
        4 | 5 => EditorCommand::FreezeFrame {
            clip,
            at: shown_at,
            duration: seconds(1.0),
            links,
        },
        6 | 7 => {
            let owner = dice.pick(&[MaskOwner::Silhouette, MaskOwner::Clip])?;
            let template = if dice.roll(2) == 0 {
                MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0))
            } else {
                MaskTemplate::cut_out(shown_object(known))
            };
            EditorCommand::EditClipMask {
                clip,
                edit: MaskEdit::Add { owner, template },
            }
        }
        8 | 9 => {
            let is_object = |mask: &&crate::model::mask::Mask| mask.shape() == MaskShape::Object;
            let mask = known.masks().masks().iter().find(is_object)?.id();
            EditorCommand::PutTitleBehind {
                clip,
                mask,
                text: "Behind".to_owned(),
            }
        }
        10 | 11 => EditorCommand::SetClipPathPoint {
            clip,
            at,
            place: MaskVector::new(dice.between(-300.0, 300.0) as f32, 40.0),
            bend: Bend::default(),
        },
        12 => EditorCommand::SetClipPlaceAxes {
            clip,
            axes: dice.pick(&[PlaceAxes::Apart, PlaceAxes::Together])?,
        },
        13 => EditorCommand::EditClipStyle {
            clip,
            edits: vec![StyleEdit::SeparateAxes(dice.roll(2) == 0)],
        },
        14 => EditorCommand::SetClipFades {
            clip,
            fades: ClipFades::new(dice.moment(1.0), dice.moment(1.0)),
        },
        15 => EditorCommand::SetClipVoiceCare {
            clip,
            care: VoiceCare::default().with_evenness(dice.between(0.0, 100.0) as f32),
        },
        16 => EditorCommand::SetClipEffectKind {
            clip,
            effect: dice.pick(known.effects().instances())?.id(),
            kind: dice
                .pick(&[BuiltInEffect::Sharpen, BuiltInEffect::Vignette])?
                .into(),
        },
        17 | 18 => EditorCommand::TrimClipsTo {
            clips: vec![clip],
            edge: dice.pick(&[ClipEdge::Start, ClipEdge::End])?,
            at: shown_at,
            gap,
            links,
        },
        19 => EditorCommand::RemoveRanges {
            ranges: vec![TimeRange::new(shown_at, plus_second(shown_at)).ok()?],
            gap,
            spared: Vec::new(),
        },
        20 => EditorCommand::PasteClipFragment {
            fragment: seen.copy_clip_fragment(&[clip]).ok()?,
            at: dice.moment(20.0),
            links,
        },
        21 => {
            let parameter = dice.pick(&known.animated_parameters())?;
            let keys = known.keyframe_track(parameter)?.keys();
            let from = keys.get(dice.roll(keys.len()))?.at;
            if dice.roll(3) == 0 {
                let way = dice.pick(&[Some(RepeatWay::Again), None])?;
                EditorCommand::RepeatClipKeyframes {
                    clip,
                    parameter,
                    way,
                }
            } else {
                EditorCommand::MoveClipKeyframes {
                    clip,
                    keys: vec![(parameter, from)],
                    by: TimeShift::between(from, at),
                }
            }
        }
        22 => EditorCommand::AddEffectFolder {
            clip,
            content: FolderContent::Existing(dice.pick(known.effects().instances())?.id()),
        },
        23 => EditorCommand::ShareClipEffect {
            clip,
            effect: dice.pick(known.effects().instances())?.id(),
            target: ShareTarget::Clips(vec![dice.pick(&others)?]),
        },
        24 => EditorCommand::EditPhysics {
            clip,
            edit: match known.physics() {
                Some(_) => PhysicsEdit::Remove,
                None => PhysicsEdit::Add(Box::new(Physics::new(PhysicsRole::Solid))),
            },
        },
        _ => {
            let track = seen.track_of_clip(clip)?.clips();
            let cuts = track.windows(2).filter_map(|pair| {
                let hidden = pair[0].cut_before(&pair[1])?;
                (hidden > Time::ZERO).then_some((pair[0].id(), hidden))
            });
            let (before, to) = dice.pick(&cuts.collect::<Vec<_>>())?;
            let from = Time::ZERO;
            EditorCommand::RestoreCuts {
                places: vec![CutPlace { before, from, to }],
                spared: Vec::new(),
            }
        }
    })
}

fn plus_second(at: Time) -> Time {
    Time::from_ticks(at.ticks() + seconds(1.0).ticks())
}

/// Предмет посреди кадра, показанный в начале клипа.
pub(in crate::editor::tests) fn shown_object(clip: &Clip) -> MaskObject {
    MaskObject {
        shown_at: clip.source_start(),
        frame: Some([0.1, 0.1, 0.9, 0.9]),
        clues: Vec::new(),
        reading: None,
        edge: ObjectEdge::Soft,
        fixes: Vec::new(),
    }
}
