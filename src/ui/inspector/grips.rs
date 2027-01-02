//! За что держатся концы верёвки и пружины и что скрепляет шарнир: строки инспектора.
use super::{
    particles::note,
    rows::{Edits, combo_row},
    selection_view::InspectorSelection,
};
use crate::model::knowledge::KnownProject;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorCommand, PhysicsEdit},
    engine::visible_area,
    model::{
        ids::ClipId,
        mask::MaskVector,
        physics::{Grip, JointKind, LinkKind, Physics, PhysicsKnob},
        project::{Clip, Project},
        shape::LineEnd,
        time::Time,
    },
    widgets::{control::Availability, menu::menu_marked_row},
};
use effect_catalog::KnobValues;
use egui::Ui;
use property::KnobValue;

const NAILED: &str = "Nailed to the picture";
const LOOSE: &str = "Loose";
const UNDER_IT: &str = "Whatever is under it";
const PICTURE: &str = "The picture";

/// Имя того, за что держатся. `None` — клип уже удалили.
fn name_of<'a>(document: &'a Project, grip: Option<&Grip>) -> Option<&'a str> {
    let held = grip?.pieces.first()?;
    document.clip(*held).map(Clip::title)
}

/// Строки концов верёвки и пружины.
pub(super) fn show_ends(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics, link): (&Clip, &Physics, LinkKind),
    availability: Availability,
    edits: &mut Edits,
) {
    if selection.single_clip().is_none() {
        return;
    }
    let document = selection.document();
    let holders = document.holders_beside(clip.id());
    let rows = [
        (LineEnd::Start, "Start", PhysicsKnob::StartHeld),
        (LineEnd::Finish, "End", PhysicsKnob::FinishHeld),
    ];
    for (end, label, knob) in rows {
        let grip = physics.grips()[end as usize].as_ref();
        let is_loose = link == LinkKind::Rope && !physics.flag(knob);
        let held = name_of(document, grip);
        let shown = if is_loose {
            LOOSE
        } else {
            held.unwrap_or(NAILED)
        };
        let mut push = |loose: bool, held: Option<&Clip>| {
            let held = held.and_then(|held| {
                let place =
                    nearest_place(&selection.known(), clip, (end, held), selection.playhead())?;
                Some((held.id(), place))
            });
            let grip = PhysicsEdit::Grip {
                end,
                held,
                seen_at: selection.playhead(),
            };
            let mut parts = vec![grip];
            if link == LinkKind::Rope && loose != is_loose {
                let value = KnobValue::Flag(!loose);
                parts.push(PhysicsEdit::Values(KnobValues::from([(knob.id(), value)])));
            }
            let parts = parts.into_iter().map(|edit| EditorCommand::EditPhysics {
                clip: clip.id(),
                edit,
            });
            edits.commands.push(EditorCommand::Group(parts.collect()));
        };
        deed::leading(ui, &["physics.grip", "physics.set"], |ui| {
            combo_row(ui, config, label, shown, availability, |menu| {
                let is_nailed = !is_loose && grip.is_none();
                if menu_marked_row(menu, NAILED, is_nailed, config).clicked() && !is_nailed {
                    push(false, None);
                }
                if link == LinkKind::Rope
                    && menu_marked_row(menu, LOOSE, is_loose, config).clicked()
                    && !is_loose
                {
                    push(true, None);
                }
                for holder in &holders {
                    // Клипы с одинаковыми именами не должны нажиматься вместе.
                    menu.push_id(("holds", holder.id()), |menu| {
                        let is_own = !is_loose && is_held_by(grip, holder.id());
                        let row = menu_marked_row(menu, holder.title(), is_own, config);
                        let row = row.about([protocol::ObjectId::Clip(holder.id().value())]);
                        if row.clicked() && !is_own {
                            push(false, Some(holder));
                        }
                    });
                }
            })
        });
    }
    if physics.grips().iter().all(Option::is_none) {
        note(
            ui,
            config,
            "Drag an end onto an object in the viewer to tie it",
        );
    }
}

fn is_held_by(grip: Option<&Grip>, holder: ClipId) -> bool {
    grip.is_some_and(|grip| grip.pieces.contains(&holder))
}

/// Точка предмета, ближайшая к концу линии: выбранный из списка предмет тянет конец не дальше, чем надо.
fn nearest_place(
    document: &KnownProject<'_>,
    clip: &Clip,
    (end, held): (LineEnd, &Clip),
    at: Time,
) -> Option<MaskVector> {
    let sights = document.sights_of(clip.id(), document.knowledge());
    let shift = clip.held_ends_at(at, &sights).shifts.ends[end as usize];
    let own = clip.shape()?.end_at(end, clip.local_time(at)).plus(shift);
    let from = clip.shown_style_at(at, &sights).on_frame(own);
    let area = visible_area(document, held, at, document.knowledge())?;
    let look = held.posed_look_at(at, &document.sights_of(held.id(), document.knowledge()));
    let spot = look.untouched(from)?.minus(area.center);
    let half = area.size.times(0.5);
    let nearest = MaskVector::new(spot.x.clamp(-half.x, half.x), spot.y.clamp(-half.y, half.y));
    Some(look.on_frame(area.center.plus(nearest)))
}

/// Строки шарнира: какой он и что скрепляет.
pub(super) fn show_joint(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (clip, physics, joint): (&Clip, &Physics, JointKind),
    availability: Availability,
    edits: &mut Edits,
) {
    deed::leading(ui, &["physics.set_joint"], |ui| {
        combo_row(ui, config, "Kind", joint.label(), availability, |menu| {
            for offered in JointKind::ALL {
                let row = menu_marked_row(menu, offered.label(), offered == joint, config);
                if row.clicked() && offered != joint {
                    edits.commands.push(EditorCommand::EditPhysics {
                        clip: clip.id(),
                        edit: PhysicsEdit::Joint(offered),
                    });
                }
            }
        })
    });
    if selection.single_clip().is_none() {
        return;
    }
    let document = selection.document();
    let holders = document.bodies_beside(clip.id());
    let [one, other] = physics.grips();
    let held = [one, other].map(|grip| grip.as_ref()?.pieces.first().copied());
    let mut fasten = |held: [Option<ClipId>; 2]| {
        edits.commands.push(EditorCommand::EditPhysics {
            clip: clip.id(),
            edit: PhysicsEdit::Fasten {
                held,
                seen_at: selection.playhead(),
            },
        });
    };
    let shown = name_of(document, one.as_ref()).unwrap_or(UNDER_IT);
    deed::leading(ui, &["physics.fasten"], |ui| {
        combo_row(ui, config, "Holds", shown, availability, |menu| {
            if menu_marked_row(menu, UNDER_IT, one.is_none(), config).clicked() && one.is_some() {
                fasten([None, None]);
            }
            for holder in &holders {
                menu.push_id(("holds", holder.id()), |menu| {
                    let is_own = held[0] == Some(holder.id());
                    let row = menu_marked_row(menu, holder.title(), is_own, config);
                    let row = row.about([protocol::ObjectId::Clip(holder.id().value())]);
                    if row.clicked() && !is_own {
                        let other = held[1].filter(|other| *other != holder.id());
                        fasten([Some(holder.id()), other]);
                    }
                });
            }
        })
    });
    if one.is_none() {
        return;
    }
    let shown = name_of(document, other.as_ref()).unwrap_or(PICTURE);
    deed::leading(ui, &["physics.fasten"], |ui| {
        combo_row(ui, config, "Fixed to", shown, availability, |menu| {
            if menu_marked_row(menu, PICTURE, other.is_none(), config).clicked() && other.is_some()
            {
                fasten([held[0], None]);
            }
            for holder in holders.iter().filter(|holder| held[0] != Some(holder.id())) {
                menu.push_id(("fixed", holder.id()), |menu| {
                    let is_own = held[1] == Some(holder.id());
                    let row = menu_marked_row(menu, holder.title(), is_own, config);
                    let row = row.about([protocol::ObjectId::Clip(holder.id().value())]);
                    if row.clicked() && !is_own {
                        fasten([held[0], Some(holder.id())]);
                    }
                });
            }
        })
    });
}
