//! Показать место и открыть в нём предмет: всё это человек видит на экране.
use super::*;
use crate::{
    editor::{CompoundEdit, CopiesEdit, ParticlesEdit, PinEdit},
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        mask::{MaskOwner, MaskTemplate, MaskVector},
        project::{FrameEdit, LinkPolicy, LookEdit, MaskEdit, SequenceId},
        settings::FrameAspectPreset,
        simulation::{ForcePush, ParticlePreset},
        table::TableSpec,
    },
    state::EditorInputZone,
};
use egui::{Key, Modifiers};
use kernel::reasons;
use operations::reasons as language;
use protocol::{Place, Sequence, VariantId};

fn show(object: &ObjectId) -> Value {
    json!({ "inside": { "object": object } })
}

/// Правка, маска, булавка, зона, сила и таблица открываются по имени, и снимок зовёт их так же.
#[test]
fn a_thing_opens_by_its_name() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    let place = MaskVector::ZERO;
    let radius = 100.0;
    for _ in 0..2 {
        desk.run(EditorCommand::AddClipEffect {
            clip: first,
            kind: EffectKind::from(BuiltInEffect::GaussianBlur),
            placement: EffectPlacement::Last,
        });
    }
    let edits = [CopiesEdit::Add(Box::default())].into_iter();
    for edit in edits.chain([1, 2].map(|_| CopiesEdit::AddZone { place, radius })) {
        desk.run(EditorCommand::EditCopies { clip: first, edit });
    }
    let at = seconds(1.0);
    let edit = PinEdit::Add { place, at };
    desk.run(EditorCommand::EditPins { clip: first, edit });
    let edit = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::whole_picture(0.5),
    };
    desk.run(EditorCommand::EditClipMask { clip: first, edit });
    desk.app().create_particles(ParticlePreset::all()[0].id());
    desk.window().settle();
    let cloud = desk.app().state.selection().clips()[0];
    for _ in 0..2 {
        let push = ForcePush::ALL[0];
        let edit = ParticlesEdit::AddForce {
            push,
            place,
            radius,
        };
        desk.run(EditorCommand::EditParticles { clip: cloud, edit });
    }
    let sheet = sheets::read_cells("Name\nOne").unwrap().sheet;
    let table = desk.app().add_table(TableSpec {
        name: "People".to_owned(),
        sheet,
        file: None,
        mark: None,
    });
    desk.app().close_table();
    desk.app().state.select_nothing();
    desk.app().state.mask_tool.close();
    desk.app().state.pin_tool.close();
    desk.window().settle();

    let document = desk.app().document().clone();
    let own = document.clip(first).unwrap();
    let forces = document.clip(cloud).unwrap().simulation().unwrap();
    let number = first.value();
    let effect = ObjectId::Effect(own.effects().instances()[1].id().value());
    let mask = ObjectId::Mask(own.all_masks().next().unwrap().1.id().value());
    let pin = ObjectId::Pin {
        clip: number,
        pin: own.pins().unwrap().numbers().next().unwrap().value(),
    };
    let zone = ObjectId::Zone {
        clip: number,
        zone: own.copies().unwrap().zones().nth(1).unwrap().value(),
    };
    let force = ObjectId::Force {
        clip: cloud.value(),
        force: forces.forces().nth(1).unwrap().value(),
    };
    let table = ObjectId::Table(table.unwrap().value());
    desk.done("window.show", show(&effect));
    let open = desk.state();
    assert_eq!(open.open.effect.as_ref(), Some(&effect));
    assert_eq!(open.chosen.clips, [clip(first)], "клип не выбран");
    desk.done("window.show", show(&mask));
    assert_eq!(desk.state().open.mask.as_ref(), Some(&mask));
    desk.done("window.show", show(&pin));
    let open = desk.state().open;
    assert_eq!((open.pin.as_ref(), open.mask), (Some(&pin), None));
    desk.done("window.show", show(&zone));
    assert_eq!(desk.state().open.zone.as_ref(), Some(&zone));
    desk.done("window.show", show(&force));
    let state = desk.state();
    assert_eq!(state.open.force.as_ref(), Some(&force));
    assert_eq!(state.chosen.clips, [clip(cloud)]);
    desk.done("window.show", show(&table));
    assert_eq!(desk.state().open.table.as_ref(), Some(&table));
    // Клавиши остались у монтажа, где человек и работал.
    assert_eq!(desk.app().state.input_zone(), EditorInputZone::Timeline);
    desk.done("window.show", json!({ "inside": "nothing" }));
    let open = desk.state().open;
    assert_eq!((open.table, open.pin, open.mask), (None, None, None));

    // Плейхед ушёл с клипа: прикалывать вслепую не дают, и об этом сказано.
    desk.done("player.seek", json!({ "at": "6s" }));
    let refusal = desk.refusal("window.show", show(&pin));
    let reason = Some(reasons::WINDOW_CLIP_OUT_OF_SIGHT);
    assert_eq!(refusal.reason.as_deref(), reason);
    assert_eq!(refusal.details["why"], json!("beside_playhead"));
    assert_eq!(desk.state().open.pin, None);
    // Пропавшее и то, что не открывают.
    let gone = desk.refused("window.show", show(&ObjectId::Effect(9_999)));
    assert_eq!(gone, language::EFFECT_NOT_FOUND);
    let plain = desk.refused("window.show", show(&clip(first)));
    assert_eq!(plain, language::CLIP_NOT_COMPOUND);
}

/// Внутрь графики и обратно, в ветку и обратно: место в снимке то, о котором просили.
#[test]
fn a_place_is_shown_and_told() {
    let mut desk = Desk::new();
    let second = desk.video(1);
    desk.run(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![second],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    let graphic = desk.app().state.selection().clips()[0];
    desk.app().state.select_nothing();
    desk.window().seek(5.0);
    let main = desk.state().place;
    assert_eq!(main, Place::root(VariantId::MAIN));
    // Через клип — как двойным щелчком: плейхед на той же картинке.
    desk.done("window.show", show(&clip(graphic)));
    let inside = desk.state();
    assert!(matches!(inside.place.sequence, Sequence::Compound(_)));
    assert_eq!(inside.player.at, "1s");
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 1, "стёрли внутри графики");
    desk.done("window.show", json!({ "place": main }));
    assert_eq!(desk.app().controller.place().sequence, SequenceId::Root);
    // И по адресу.
    desk.done("window.show", json!({ "place": inside.place }));
    assert_eq!(desk.state().place, inside.place);

    let variant = desk.app().controller.make_variant("Try").unwrap();
    desk.window().settle();
    desk.done("window.show", json!({ "place": Place::root(variant) }));
    assert_eq!(desk.app().controller.variant(), variant);
    let there = desk.state().place;
    // Ни ветки, ни графики с таким номером нет: окно осталось где было.
    let lost = json!({ "place": Place::root(VariantId(77)) });
    assert_eq!(
        desk.refused("window.show", lost),
        reasons::VARIANT_NOT_FOUND
    );
    let lost = Place {
        sequence: Sequence::Compound(9_999),
        ..Place::root(VariantId::MAIN)
    };
    let refused = desk.refused("window.show", json!({ "place": lost }));
    assert_eq!(refused, language::SEQUENCE_GONE);
    assert_eq!(desk.state().place, there);
}

/// Программа добавила клип и тут же просит его показать: окно о нём уже знает.
#[test]
fn what_a_program_just_made_is_found() {
    let mut desk = Desk::new();
    let client = desk.client.clone();
    let made = desk.bench.while_it_lives(move || {
        let place = Place::root(VariantId::MAIN);
        let now = client.situation().unwrap().revision;
        let edit = client.edit(place, now);
        let receipt = edit.command("marker.add", json!({ "at": "7s" })).send();
        let marker = receipt.unwrap().created.first().unwrap().object.clone();
        client
            .select(WindowChoice::Marker(marker.clone()))
            .map(|()| marker)
    });
    assert_eq!(desk.state().chosen.marker, Some(made.unwrap()));
}

/// То же, когда правка и просьба пришли между двумя шагами одного кадра: новое догоняют прямо перед просьбой.
#[test]
fn what_was_made_within_the_frame_is_found() {
    let mut desk = Desk::new();
    let marker = desk.queued(
        |client| {
            let place = Place::root(VariantId::MAIN);
            let now = client.situation().unwrap().revision;
            let edit = client.edit(place, now);
            let receipt = edit.command("marker.add", json!({ "at": "7s" })).send();
            let marker = receipt.unwrap().created.first().unwrap().object.clone();
            let chosen = client.select(WindowChoice::Marker(marker.clone()));
            chosen.map(|()| marker)
        },
        |desk| {
            let context = desk.window().harness.ctx.clone();
            desk.app().follow_door(&context);
        },
    );
    assert_eq!(desk.state().chosen.marker, Some(marker.unwrap()));
}

/// Вид графики и формат кадра — часть места: программа называет их, и окно их надевает.
#[test]
fn a_look_and_a_format_are_shown_by_the_place() {
    let mut desk = Desk::new();
    desk.run(EditorCommand::Frames(FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    }));
    let tall = desk.state().place;
    assert!(tall.format.is_some(), "новый формат не надет");
    desk.done(
        "window.show",
        json!({ "place": Place::root(VariantId::MAIN) }),
    );
    assert_eq!(desk.app().controller.place().format, None);
    desk.done("window.show", json!({ "place": tall }));
    assert_eq!(desk.state().place, tall);

    let second = desk.video(1);
    desk.run(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![second],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    let graphic = desk.app().state.selection().clips()[0];
    let compound = desk.app().document().clip(graphic).unwrap().compound();
    desk.done("window.show", show(&clip(graphic)));
    let edit = LookEdit::Add { like: None };
    desk.run(EditorCommand::Compound(CompoundEdit::Look {
        compound: compound.unwrap(),
        edit,
    }));
    let worn = desk.state().place;
    assert!(worn.look.is_some(), "новый вид не надет");
    let first = Place {
        look: None,
        ..worn.clone()
    };
    desk.done("window.show", json!({ "place": first }));
    assert!(desk.app().document().worn_look().is_none());
    desk.done("window.show", json!({ "place": worn }));
    assert_eq!(desk.state().place, worn);
    let mut lost = serde_json::to_value(&worn).unwrap();
    lost["look"] = json!("no-such-look");
    let refused = desk.refused("window.show", json!({ "place": lost }));
    assert_eq!(refused, language::LOOK_GONE);
    assert_eq!(desk.state().place, worn);
}

/// Путь отслеженного предмета открывают и закрывают по просьбе.
#[test]
fn a_tracked_object_is_shown_and_hidden() {
    use crate::app::tracking_desk::tests::{draw_box, finish, objects, opened};
    let (mut window, _) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    let object = objects(&window)[0].0;
    let mut desk = Desk::around(window);
    desk.done("window.show", json!({ "inside": "nothing" }));
    assert_eq!(desk.state().open.tracked_object, None);
    let name = ObjectId::TrackedObject(object.value());
    desk.done("window.show", show(&name));
    assert_eq!(desk.state().open.tracked_object, Some(name));
    assert_eq!(desk.app().state.track_tool.open_object(), Some(object));
}
