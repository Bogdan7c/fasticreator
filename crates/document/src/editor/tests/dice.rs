//! Случайные правки: бросок кости выбирает команду, а её цель — из самого документа.
//!
//! Последовательность задаёт число, поэтому найденная поломка повторяется. Больше прогонов:
//! `FASTICREATOR_RANDOM_EDITS=300 cargo test -p document random`.
mod playing;
mod rebuilding;
mod tying;

pub(super) use rebuilding::shown_object;

use super::*;
use crate::{
    editor::{CopiesEdit, PinEdit},
    model::{
        clip_style::StyleEdit,
        creative::{EffectPlacement, Joint},
        effects::BuiltInEffect,
        fixtures::{Fixture, FixtureId},
        frame_place::Fit,
        keyframe::{KeyframeParameter, StyleParameter},
        mask::{MaskShape, MaskTemplate, MaskVector},
        project::{
            Clip, ClipPace, FrameEdit, GapPolicy, LinkPolicy, LookEdit, MaskEdit, NewRow,
            NewTrackPlace, Place, SequenceId, Track, TrackEffectChange,
        },
        sound_mix::{Balance, Volume},
        text::{TextColor, TextEdit, TextParameter, TextRange},
    },
    project_file::{decode, encode},
};
use property::KnobValue;

/// Сколько последовательностей прогнать, если не сказано иначе.
const USUAL_RUNS: u64 = 12;

/// Числа последовательностей для одной проверки. `FASTICREATOR_RANDOM_EDITS` — сколько их (`300`) или какие именно (`693..694`):
/// так одну неудачную повторяют отдельно, а следующий раз идут по новым. Без просьбы идут и по таким, которые ещё и связывают.
pub(crate) fn runs() -> impl Iterator<Item = u64> {
    let from = tying::FIRST_TYING_SEED;
    let usual = (0..USUAL_RUNS).chain(from..from + USUAL_RUNS);
    let asked = asked_runs();
    let usual = usual.filter(move |_| asked.is_none());
    asked_runs().into_iter().flatten().chain(usual)
}

pub(super) fn asked_runs() -> Option<std::ops::Range<u64>> {
    let asked = std::env::var("FASTICREATOR_RANDOM_EDITS").ok()?;
    let number = |text: &str| -> u64 {
        let known = text.trim().parse();
        known.unwrap_or_else(|_| panic!("FASTICREATOR_RANDOM_EDITS: не число в «{asked}»"))
    };
    Some(match asked.split_once("..") {
        Some((from, to)) => number(from)..number(to),
        None => 0..number(&asked),
    })
}

/// Сколько видов правок бросает сама [`random_command`]; остальные перестраивают монтаж.
const USUAL_SIDES: usize = 52;
/// А после этих начинаются правки музыки.
const REBUILT_SIDES: usize = USUAL_SIDES + rebuilding::SIDES;

/// Простой повторяемый генератор: качества случайности тесту хватает, а зависимости нет.
pub(crate) struct Dice {
    state: u64,
    is_tying: bool,
}

impl Dice {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            // Соседние числа иначе дали бы похожие начала.
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66,
            is_tying: seed >= tying::FIRST_TYING_SEED,
        }
    }

    /// Связывает ли эта последовательность клипы друг с другом.
    pub(crate) const fn is_tying(&self) -> bool {
        self.is_tying
    }

    pub(crate) fn roll(&mut self, sides: usize) -> usize {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.state >> 33) as usize) % sides
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.roll(1000) as f64 / 999.0
    }

    /// Момент на сетке в четверть секунды: клипы чаще встают встык и чаще сталкиваются.
    pub(crate) fn moment(&mut self, longest: f64) -> Time {
        seconds((self.between(0.0, longest) * 4.0).round() / 4.0)
    }

    pub(crate) fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.roll(items.len())].clone())
    }

    fn color(&mut self) -> TextColor {
        let mut part = || self.roll(256) as u8;
        TextColor::rgba(part(), part(), part(), u8::MAX)
    }
}

/// Документ со всем, что бывает: файлы, звук, титры, составной клип с двумя видами и второй формат кадра.
pub(crate) fn rich_document() -> Project {
    let mut controller = Viewer::new(Fixture::load(FixtureId::MixedMedia).into_project());
    let titles = clips_where(controller.document(), |clip| {
        clip.text_presentation().is_some()
    });
    let fold = EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![titles[0]],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    });
    apply_ok(&mut controller, fold);
    let compound = controller.document().compounds()[0].id();
    let edit = LookEdit::Add { like: None };
    let look = EditorCommand::Compound(CompoundEdit::Look { compound, edit });
    apply_ok(&mut controller, look);
    let tall = EditorCommand::Frames(FrameEdit::Add {
        size: FrameSize::new(1080, 1920).unwrap(),
        name: "Tall".to_owned(),
    });
    apply_ok(&mut controller, tall);
    controller.confirmed_document().clone()
}

pub(crate) fn clips_where(document: &Project, wanted: impl Fn(&Clip) -> bool) -> Vec<ClipId> {
    let clips = document.tracks().iter().flat_map(Track::clips);
    clips.filter(|clip| wanted(clip)).map(Clip::id).collect()
}

/// То же, а у связывающей последовательности — ещё и то, что связывать.
pub(crate) fn rich_document_for(dice: &Dice) -> Project {
    let document = rich_document();
    if dice.is_tying() {
        tying::with_more_to_tie(document)
    } else {
        document
    }
}

/// Документ после дороги через файл: каким его откроют.
pub(crate) fn reopened(document: &Project) -> Result<Project, String> {
    let bytes = encode(document).map_err(|error| format!("{error:?}"))?;
    let opened = decode(&bytes).map_err(|error| format!("{error:?}"))?;
    Ok(EditorController::new(opened).confirmed_document().clone())
}

/// Место для правки: чаще главный монтаж, реже внутренность графики, её второй вид или другой формат.
pub(crate) fn random_place(dice: &mut Dice, document: &Project) -> Place {
    let compound = if dice.is_tying() {
        dice.pick(document.compounds())
    } else {
        document.compounds().first().cloned()
    };
    match (dice.roll(8), compound) {
        (0, _) => Place {
            format: document.formats().iter().next().map(|format| format.id()),
            ..Place::MAIN
        },
        (1, Some(compound)) => Place::of(SequenceId::Compound(compound.id())),
        (2, Some(compound)) => Place {
            look: compound.looks().get(1).map(|look| look.id()),
            ..Place::of(SequenceId::Compound(compound.id()))
        },
        _ => Place::MAIN,
    }
}

/// Случайная правка документа `seen`, каким его видно с места правки. `None` — выпало то, чему здесь нет цели.
pub(crate) fn random_command(dice: &mut Dice, seen: &Project) -> Option<EditorCommand> {
    if let Some(tie) = tying::maybe_tie(dice, seen) {
        return Some(tie);
    }
    let clips = clips_where(seen, |_| true);
    let clip = dice.pick(&clips)?;
    let known = seen.clip(clip)?;
    let tracks: Vec<TrackId> = seen.tracks().iter().map(Track::id).collect();
    let track = dice.pick(&tracks)?;
    let links = LinkPolicy::PreserveLinks;
    let length = known.duration().as_secs_f64();
    let at = dice.moment(length);
    Some(match dice.roll(REBUILT_SIDES + playing::SIDES) {
        REBUILT_SIDES.. => playing::random_playing(dice, seen)?,
        USUAL_SIDES.. => rebuilding::random_rebuilding(dice, seen, (clip, known))?,
        0..=3 => EditorCommand::MoveClip {
            clip,
            to_track: track,
            start: dice.moment(20.0),
        },
        4 | 5 => EditorCommand::TrimClip {
            clip,
            edge: dice.pick(&[ClipEdge::Start, ClipEdge::End])?,
            at: Time::from_ticks(known.start().ticks() + at.ticks()),
        },
        6 => EditorCommand::SplitClips {
            clips: vec![clip],
            at: Time::from_ticks(known.start().ticks() + at.ticks()),
            links,
        },
        7 => EditorCommand::DeleteClips {
            clips: vec![clip],
            gap: dice.pick(&[GapPolicy::Keep, GapPolicy::CloseOnMainTrack])?,
            links,
        },
        8 => EditorCommand::MoveToNewTrack(NewRow {
            kind: seen.track_of_clip(clip)?.kind(),
            place: dice.pick(&[NewTrackPlace::Above(track), NewTrackPlace::Bottom])?,
            clips: vec![(clip, dice.moment(20.0))],
        }),
        9..=12 => EditorCommand::EditClipStyle {
            clip,
            edits: vec![StyleEdit::Number(
                dice.pick(&StyleParameter::ALL)?,
                dice.between(1.0, 90.0),
            )],
        },
        13..=16 => EditorCommand::SetClipKeyframe {
            clip,
            parameter: random_knob(dice)?,
            at,
            value: KnobValue::Number(dice.between(1.0, 90.0) as f32),
        },
        17 => {
            let parameter = dice.pick(&known.animated_parameters())?;
            let keys: Vec<Time> = known
                .keyframe_track(parameter)?
                .keys()
                .iter()
                .map(|key| key.at)
                .collect();
            EditorCommand::DeleteClipKeyframe {
                clip,
                parameter,
                at: dice.pick(&keys)?,
            }
        }
        18..=20 => EditorCommand::EditClipText {
            clip: dice.pick(&clips_where(seen, |clip| {
                matches!(clip.content(), ClipContent::Text { .. })
            }))?,
            edit: random_text(dice)?,
        },
        21 => EditorCommand::AddClipEffect {
            clip,
            kind: BuiltInEffect::GaussianBlur.into(),
            placement: EffectPlacement::Last,
        },
        22 | 23 => {
            let effect = dice.pick(known.effects().instances())?;
            if dice.roll(3) == 0 {
                let effect = effect.id();
                EditorCommand::RemoveClipEffect { clip, effect }
            } else {
                let knob = dice.pick(effect.kind().knobs())?.id();
                let value = KnobValue::Number(dice.between(0.0, 50.0) as f32);
                EditorCommand::SetClipEffectKnobs {
                    clip,
                    effect: effect.id(),
                    values: [(knob, value)].into_iter().collect(),
                }
            }
        }
        24 | 25 => EditorCommand::SetTrackState {
            track,
            state: dice.pick(&[
                TrackState::Muted(true),
                TrackState::Visibility(false),
                TrackState::Visibility(true),
                TrackState::Volume(Volume::from_db(-6.0)),
                TrackState::Volume(Volume::from_db(3.0)),
                TrackState::Balance(Balance::from_percent(40.0)),
                TrackState::Solo(true),
            ])?,
        },
        26 | 27 => EditorCommand::AddMarker {
            at: dice.moment(20.0),
        },
        28 | 29 => {
            let markers: Vec<MarkerId> = seen.markers().iter().map(|marker| marker.id()).collect();
            let marker = dice.pick(&markers)?;
            match dice.roll(3) {
                0 => EditorCommand::DeleteMarker { marker },
                1 => EditorCommand::MoveMarker {
                    marker,
                    at: dice.moment(20.0),
                },
                _ => EditorCommand::RenameMarker {
                    marker,
                    name: format!("Mark {}", dice.roll(9)),
                },
            }
        }
        30 => {
            let (frames, seconds) = dice.pick(&[(24_000, 1001), (25, 1), (50, 1)])?;
            let rate = FrameRate::new(frames, seconds).unwrap();
            EditorCommand::EditProjectSettings {
                edits: vec![SettingsEdit::FrameRate(rate)],
            }
        }
        31 | 32 => {
            let track = seen.track_of_clip(clip)?.clips();
            let pairs: Vec<Joint> = track
                .windows(2)
                .map(|pair| Joint::Cut {
                    outgoing: pair[0].id(),
                    incoming: pair[1].id(),
                })
                .collect();
            EditorCommand::AddTransition {
                joint: dice.pick(&pairs)?,
                duration: seconds(0.5),
                kind: crate::test_support::transition("cross_dissolve"),
            }
        }
        33 => {
            let transitions: Vec<_> = seen.transitions().iter().map(|one| one.id()).collect();
            let transition = dice.pick(&transitions)?;
            EditorCommand::RemoveTransition { transition }
        }
        34 => EditorCommand::LinkClips {
            clips: vec![clip, dice.pick(&clips)?],
        },
        35 => EditorCommand::UnlinkClips { clips: vec![clip] },
        36 | 37 => {
            let parent = dice.pick(&clips)?;
            EditorCommand::Family(FamilyEdit::SetParent {
                clip,
                parent: dice.pick(&[Some(parent), None])?,
                at: known.start(),
            })
        }
        38 => {
            let masks: Vec<_> = known.all_masks().map(|(_, mask)| mask.id()).collect();
            let edit = match dice.pick(&masks) {
                Some(mask) if dice.roll(2) == 0 => MaskEdit::Remove { mask },
                _ => MaskEdit::Add {
                    owner: crate::model::mask::MaskOwner::Clip,
                    template: MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0)),
                },
            };
            EditorCommand::EditClipMask { clip, edit }
        }
        39 => EditorCommand::SetClipsEnabled {
            clips: vec![clip],
            enabled: !known.enabled(),
            links,
        },
        40 | 41 => EditorCommand::MoveClipEffect {
            clip,
            effect: dice.pick(known.effects().instances())?.id(),
            placement: dice.pick(&[EffectPlacement::First, EffectPlacement::Last])?,
        },
        42 | 43 => random_look_edit(dice, seen)?,
        44 => EditorCommand::EditProjectSettings {
            edits: vec![SettingsEdit::Master(Volume::from_db(
                dice.between(-9.0, 9.0),
            ))],
        },
        45 => EditorCommand::SetClipSpeeds {
            paces: vec![ClipPace {
                clip,
                speed: dice
                    .pick(&[Speed::from_multiplier(2.0).unwrap(), Speed::NORMAL])?
                    .into(),
            }],
            gap: GapPolicy::Keep,
            links,
        },
        46 => EditorCommand::ChangeTrackEffects {
            track,
            change: TrackEffectChange::Add(BuiltInEffect::HighPass.into()),
        },
        47 => EditorCommand::EditPins {
            clip,
            edit: PinEdit::Add {
                place: MaskVector::new(dice.between(-50.0, 50.0) as f32, 0.0),
                at: known.start(),
            },
        },
        48 => random_copies_edit(dice, known),
        // Внутри графики форматов нет: её содержимое живёт в кадре материала.
        49 if seen.place().sequence == SequenceId::Root => {
            let format = seen.formats().iter().next()?.id();
            let clips = vec![clip];
            let fit = dice.pick(&[Fit::Auto, Fit::Fill, Fit::Whole])?;
            EditorCommand::Frames(FrameEdit::Fit { format, clips, fit })
        }
        _ => {
            let start = dice.moment(20.0);
            let spec = ClipSpec::text("Title", "Fresh words", {
                TimeRange::new(
                    start,
                    Time::from_ticks(start.ticks() + seconds(2.0).ticks()),
                )
                .unwrap()
            });
            EditorCommand::ConnectClip { spec }
        }
    })
}

fn random_look_edit(dice: &mut Dice, seen: &Project) -> Option<EditorCommand> {
    let compound = dice.pick(seen.compounds())?;
    let look = dice.pick(compound.looks()).map(|look| look.id());
    let name = format!("Look {}", dice.roll(9));
    let edit = match (dice.roll(5), look) {
        (0, like) => CompoundEdit::Look {
            compound: compound.id(),
            edit: LookEdit::Add { like },
        },
        (1, Some(look)) => CompoundEdit::Look {
            compound: compound.id(),
            edit: LookEdit::Rename { look, name },
        },
        (2, Some(look)) => CompoundEdit::Look {
            compound: compound.id(),
            edit: LookEdit::Remove(look),
        },
        _ => CompoundEdit::Rename {
            compound: compound.id(),
            name,
        },
    };
    Some(EditorCommand::Compound(edit))
}

fn random_copies_edit(dice: &mut Dice, clip: &Clip) -> EditorCommand {
    let edit = match (clip.copies(), dice.roll(4)) {
        (None, _) => CopiesEdit::Add(Box::default()),
        (Some(_), 0) => CopiesEdit::Remove,
        (Some(_), _) => CopiesEdit::AddZone {
            place: MaskVector::new(dice.between(-90.0, 90.0) as f32, 0.0),
            radius: 40.0,
        },
    };
    EditorCommand::EditCopies {
        clip: clip.id(),
        edit,
    }
}

fn random_knob(dice: &mut Dice) -> Option<KeyframeParameter> {
    dice.pick(&[
        StyleParameter::Opacity.into(),
        StyleParameter::Scale.into(),
        StyleParameter::Rotation.into(),
        KeyframeParameter::Text(TextParameter::Size),
    ])
}

fn random_text(dice: &mut Dice) -> Option<TextEdit> {
    let range: TextRange = 0..2;
    Some(match dice.roll(6) {
        0 => TextEdit::Write(format!("Words {}", dice.roll(100))),
        1 => TextEdit::Values(vec![(
            TextParameter::Size,
            dice.between(10.0, 200.0) as f32,
        )]),
        2 => TextEdit::Ink {
            ink: crate::model::text::TextInk::Fill,
            color: dice.color(),
        },
        3 => TextEdit::PartColor {
            range,
            color: dice.color(),
        },
        4 => TextEdit::Align(crate::model::text::TextAlignment::Left),
        _ => TextEdit::ResetPart { range },
    })
}

/// Чем документы отличаются: строки их описаний, которых нет у другого. Нужно только сообщению о поломке.
pub(crate) fn told_apart(one: &Project, other: &Project) -> String {
    let lines = |document: &Project| -> Vec<String> {
        let tracks: Vec<_> = document.sequences().collect();
        let clips = tracks.iter().flat_map(|(_, montage)| montage.clips());
        let clips = clips.chain(document.look_clips());
        let told = clips.map(|clip| format!("{clip:#?}")).collect::<String>();
        told.lines().map(str::to_owned).collect()
    };
    let (one, other) = (lines(one), lines(other));
    let at = one.iter().zip(&other).position(|(one, other)| one != other);
    let at = at.unwrap_or(one.len().min(other.len()));
    let near = |lines: &[String]| {
        let from = at.saturating_sub(6);
        lines[from..lines.len().min(at + 4)].join("\n")
    };
    format!("было\n{}\nстало\n{}", near(&one), near(&other))
}
