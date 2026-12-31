//! Программа указывает, а выбирает человек: ни одна его клавиша от чужой просьбы не меняется.
use super::*;
use crate::{
    app::{note_tests, pin_tests},
    editor::{CompoundEdit, CopiesEdit, DocumentOrigin, ParticlesEdit, PinEdit},
    library::CardKey,
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        keyframe::{KeyframeParameter, StyleParameter},
        mask::{MaskOwner, MaskTemplate, MaskVector},
        project::{LinkPolicy, MaskEdit, SequenceId},
        simulation::{ForcePush, ParticlePreset},
    },
    session::door::DoorAction,
    state::last_choice::LastChoice,
};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use kernel::reasons;
use operations::reasons as language;
use protocol::{ConnectorId, Place, Sequence, VariantId, window::ChosenKey};

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

/// Клип, на котором есть всё, на что можно указать, и облако частиц с силой.
struct Things {
    clip: ClipId,
    cloud: ClipId,
    names: Vec<ObjectId>,
}

fn with_everything(desk: &mut Desk) -> Things {
    let own = desk.video(0);
    let place = MaskVector::ZERO;
    let radius = 100.0;
    let at = seconds(1.0);
    desk.run(EditorCommand::AddClipEffect {
        clip: own,
        kind: EffectKind::from(BuiltInEffect::GaussianBlur),
        placement: EffectPlacement::Last,
    });
    for edit in [
        CopiesEdit::Add(Box::default()),
        CopiesEdit::AddZone { place, radius },
    ] {
        desk.run(EditorCommand::EditCopies { clip: own, edit });
    }
    let edit = PinEdit::Add { place, at };
    desk.run(EditorCommand::EditPins { clip: own, edit });
    let edit = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::whole_picture(0.5),
    };
    desk.run(EditorCommand::EditClipMask { clip: own, edit });
    desk.app().create_particles(ParticlePreset::all()[0].id());
    desk.window().settle();
    let cloud = desk.app().state.selection().clips()[0];
    let edit = ParticlesEdit::AddForce {
        push: ForcePush::ALL[0],
        place,
        radius,
    };
    desk.run(EditorCommand::EditParticles { clip: cloud, edit });
    desk.app().state.mask_tool.close();
    desk.app().state.pin_tool.close();
    desk.app().state.select_nothing();
    desk.window().settle();

    let document = desk.app().document().clone();
    let (known, number) = (document.clip(own).unwrap(), own.value());
    let forces = document.clip(cloud).unwrap().simulation().unwrap();
    let names = vec![
        clip(own),
        ObjectId::Effect(known.effects().instances()[0].id().value()),
        ObjectId::Mask(known.all_masks().next().unwrap().1.id().value()),
        ObjectId::Pin {
            clip: number,
            pin: known.pins().unwrap().numbers().next().unwrap().value(),
        },
        ObjectId::Zone {
            clip: number,
            zone: known.copies().unwrap().zones().next().unwrap().value(),
        },
        ObjectId::Force {
            clip: cloud.value(),
            force: forces.forces().next().unwrap().value(),
        },
    ];
    Things {
        clip: own,
        cloud,
        names,
    }
}

/// До кнопки человек занимался библиотекой.
fn choose_a_card(desk: &mut Desk) -> LastChoice {
    let source = desk.app().document().media_sources()[0].id();
    desk.app().state.choose_card(CardKey::Source(source));
    desk.app().state.last_choice()
}

/// Каждый вид указанного подсвечен и подписан, а в окне при этом не изменилось ничего из того, к чему относятся клавиши. По Show
/// окно выбирает клип и открывает названное.
#[test]
fn everything_is_pointed_at_and_opened_by_the_person() {
    let mut desk = Desk::new();
    let Things {
        clip: own,
        cloud,
        names,
    } = with_everything(&mut desk);
    desk.window().seek(6.0);
    let before = uncounted(desk.state());
    for name in names {
        desk.point(json!({ "object": name }), "look here");
        assert_eq!(uncounted(desk.state()), before, "{name:?}");
        assert!(desk.is_shown("Show"), "{name:?}: подписи нет");
        let owner = if matches!(name, ObjectId::Force { .. }) {
            cloud
        } else {
            own
        };
        assert!(
            desk.app().state.pointing.at_clip(owner).is_some(),
            "{name:?}"
        );

        let was = choose_a_card(&mut desk);
        desk.window().click("Show");
        // Delete теперь о показанном, чем бы ни занимались до этого.
        assert_ne!(desk.app().state.last_choice(), was, "{name:?}");
        let after = desk.state();
        assert_eq!(after.chosen.clips, [clip(owner)], "{name:?}");
        let open = [
            after.open.effect,
            after.open.mask,
            after.open.pin,
            after.open.zone,
            after.open.force,
        ];
        let is_whole = name == clip(own);
        assert!(
            is_whole || open.contains(&Some(name.clone())),
            "{name:?}: {open:?}"
        );
        assert!(!desk.is_shown("Show"), "{name:?}: подсветка осталась");
        // Плейхед встал на клип: иначе показывать нечего.
        let playhead = desk.app().state.player.playhead();
        let place = desk.app().document().clip(owner).unwrap().timeline();
        assert!(place.contains(playhead), "{name:?}");

        desk.app().state.select_nothing();
        desk.app().state.mask_tool.close();
        desk.app().state.pin_tool.close();
        desk.window().seek(6.0);
        assert_eq!(uncounted(desk.state()), before, "{name:?}");
    }
}

/// Маркер, переход, ключ и отрезок: по Show выбрано ровно то же, что выбрала бы рука.
#[test]
fn time_and_joints_are_pointed_at_too() {
    let mut desk = Desk::new();
    let (first, second) = (desk.video(0), desk.video(1));
    desk.run(EditorCommand::AddMarker { at: seconds(6.0) });
    desk.app().state.select_clip(second);
    desk.app()
        .add_library_transition(crate::test_support::knob("wipe"));
    desk.run(EditorCommand::SetClipKeyframe {
        clip: first,
        parameter: OPACITY,
        at: seconds(1.0),
        value: 40.0.into(),
    });
    desk.app().state.select_nothing();
    desk.window().settle();
    let marker = ObjectId::Marker(desk.app().document().markers()[0].id().value());
    let transition = desk.app().document().transitions()[0].id();
    let transition = ObjectId::Transition(transition.value());
    let key = ChosenKey {
        clip: clip(first),
        knob: json!("opacity"),
        at: "1s".to_owned(),
    };
    let span = json!({ "from": "2s", "to": "3s" });
    let before = uncounted(desk.state());
    for (at, playhead) in [
        (json!({ "object": marker }), "6s"),
        (json!({ "object": transition }), "4s"),
        (json!({ "key": key }), "1s"),
        (json!({ "span": span }), "2s"),
    ] {
        desk.point(at.clone(), "here");
        assert_eq!(uncounted(desk.state()), before, "{at}");
        let was = choose_a_card(&mut desk);
        desk.window().click("Show");
        assert_ne!(desk.app().state.last_choice(), was, "{at}");
        let after = desk.state();
        let chosen = &after.chosen;
        let is_chosen = [
            chosen.marker.as_ref() == Some(&marker),
            chosen.transition.as_ref() == Some(&transition),
            chosen.keys == [key.clone()],
            serde_json::to_value(&after.range).unwrap() == span,
        ];
        assert_eq!(
            is_chosen.iter().filter(|is| **is).count(),
            1,
            "{at}: {after:?}"
        );
        assert_eq!(after.player.at, playhead, "{at}");
        desk.app().state.select_nothing();
        desk.app().state.timeline.range.clear();
        if desk.app().state.timeline.keys.is_open() {
            desk.app().state.toggle_key_panel();
        }
        desk.window().seek(0.0);
        assert_eq!(uncounted(desk.state()), before, "{at}");
    }
    let lost = ChosenKey {
        at: "2s".to_owned(),
        ..key
    };
    let refused = desk.refused("window.point_at", json!({ "at": { "key": lost } }));
    assert_eq!(refused, language::KEY_NOT_FOUND);
}

/// Человек выбрал клип, а программа указала на другой. Delete, вырезание и повтор относятся к выбранному им.
#[test]
fn keys_of_the_person_stay_with_his_own_choice() {
    let mut desk = Desk::new();
    let at = desk.window().point_at(6.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    let (first, second) = (desk.video(0), desk.video(1));
    let own = desk.app().state.selection().clips().to_vec();
    assert!(own.contains(&second) && !own.contains(&first));
    let copied = desk.app().document().copy_clip_fragment(&own).unwrap();

    desk.point(json!({ "object": clip(first) }), "this one");
    desk.window().press(Modifiers::CTRL, Key::D);
    assert_eq!(desk.count(TrackKind::Video), 3);
    assert_eq!(desk.video(0), first);
    desk.window().press(Modifiers::CTRL, Key::Z);
    desk.app().state.set_selection(&own, false);
    // Вырезают только то, что уже показали выбранным.
    desk.window().settle();
    desk.window().harness.event(Event::Cut);
    desk.window().settle();
    assert_eq!(desk.app().clipboard, Some(copied));
    assert_eq!((desk.count(TrackKind::Video), desk.video(0)), (1, first));
    // Своего у человека больше нет, и клавиша не трогает указанного.
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 1);
    // Нажал Show — выбрал сам.
    desk.window().click("Show");
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 0);
}

/// Ноты выбраны, а программа указала на видео. Панель нот на месте, и Ctrl+D повторяет то, что человек видит.
#[test]
fn chosen_notes_stay_on_the_screen() {
    let mut window = crate::app::note_tests::window_with("Bell");
    let at = crate::app::note_tests::place(&window, 2.1, 0);
    // Первый щелчок ставит ноту, второй её выбирает.
    for _ in 0..2 {
        window.click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    }
    window.press(Modifiers::CTRL, Key::A);
    let chosen = window.app().state.timeline.notes.selected().to_vec();
    assert_eq!(chosen.len(), 1);
    let mut desk = Desk::around(window);
    let video = desk.video(0);
    desk.point(json!({ "object": clip(video) }), "listen to this");
    assert!(desk.is_shown("Draw notes here"), "сетка нот исчезла");
    assert_eq!(desk.app().state.timeline.notes.selected(), chosen);
    desk.window().press(Modifiers::CTRL, Key::D);
    assert_eq!(crate::app::note_tests::score(desk.window()).len(), 2);
    assert_eq!(desk.count(TrackKind::Video), 1, "повторили невидимое");
}

/// Подсветка у программы одна. Гаснет она по просьбе самой программы, от креста, с пропажей предмета, когда коннектору закрыли
/// вход, и со сменой проекта. Уход программы её не гасит: короткий сценарий показал и закончил.
#[test]
fn a_highlight_goes_out() {
    let mut desk = Desk::new();
    let (first, second) = (desk.video(0), desk.video(1));
    let lit = |desk: &mut Desk| {
        let pointing = &desk.app().state.pointing;
        [first, second].map(|clip| pointing.at_clip(clip).is_some())
    };
    desk.point(json!({ "object": clip(first) }), "one");
    desk.point(json!({ "object": clip(second) }), "two");
    assert_eq!(lit(&mut desk), [false, true]);
    desk.done("window.point_at", json!({ "at": "nothing" }));
    assert_eq!(lit(&mut desk), [false, false]);
    assert!(!desk.is_shown("Show"));

    desk.point(json!({ "object": clip(first) }), "one");
    desk.window().click("Close the note");
    assert_eq!(lit(&mut desk), [false, false]);

    // Две программы — две подсветки, а подпись видна последняя.
    let grants = vec![grant(Right::ReadProject), grant(Right::ControlPlayback)];
    let (connector, secret) = desk.bench.connector("Script", grants);
    let points = |desk: &mut Desk, at: ClipId| {
        let script = desk.bench.enter(&connector, &secret);
        let at = json!({ "at": { "object": clip(at) } });
        desk.bench.act(&script, "window.point_at", at).unwrap();
        let id = script.id();
        drop(script);
        desk.until("программа не ушла", |desk| {
            let connectors = desk.app().door_view().connectors.into_iter();
            let mut here = connectors.flat_map(|own| own.clients);
            here.all(|own| own.id != id)
        });
        desk.window().settle();
    };
    desk.point(json!({ "object": clip(first) }), "one");
    points(&mut desk, second);
    assert_eq!(lit(&mut desk), [true, true], "погасла с уходом программы");
    assert!(desk.reads("Script points at") && desk.reads("1 more"));
    // Тот же сценарий пришёл ещё раз: подсветка у него по-прежнему одна.
    points(&mut desk, first);
    assert_eq!(lit(&mut desk), [true, false]);
    points(&mut desk, second);
    let id = ConnectorId::new(&connector).unwrap();
    let closed = desk.app().door.carry_out(DoorAction::Disconnect(id));
    closed.unwrap();
    desk.window().settle();
    assert_eq!(
        lit(&mut desk),
        [true, false],
        "вход закрыт, а подсветка горит"
    );
    assert!(desk.reads("Helper points at"));

    desk.app().state.select_clip(first);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert!(desk.app().state.pointing.is_empty(), "указывают на стёртое");

    desk.point(json!({ "object": clip(second) }), "two");
    let twin = desk.app().document().clone();
    desk.app().replace_document(twin, DocumentOrigin::New);
    desk.window().settle();
    assert_eq!(lit(&mut desk), [false, false], "пережила проект");
}

/// Вещь в другом монтаже: без адреса отказ говорит, где она, а с адресом подписана и там же показана по Show. Под тем же номером
/// в другой ветке лежит другое, и там не подсвечено ничего.
#[test]
fn a_thing_elsewhere_is_shown_in_its_place() {
    let mut desk = Desk::new();
    let folded = desk.video(1);
    desk.run(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![folded],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    desk.app().state.select_nothing();
    let object = json!({ "object": clip(folded) });
    let refusal = desk.refusal("window.point_at", json!({ "at": object }));
    let reason = Some(reasons::WINDOW_OTHER_MONTAGE);
    assert_eq!(refusal.reason.as_deref(), reason);
    let there: Place = serde_json::from_value(refusal.details["place"].clone()).unwrap();
    assert!(matches!(there.sequence, Sequence::Compound(_)));
    let main = desk.state().place;
    desk.done("window.point_at", json!({ "place": there, "at": object }));
    assert_eq!(desk.state().place, main, "человека увели");
    assert_eq!(desk.app().state.pointing.at_clip(folded), None);
    desk.window().click("Show");
    assert_eq!(desk.state().place, there);
    assert_eq!(desk.state().chosen.clips, [clip(folded)]);
    desk.app().open_sequence(SequenceId::Root);
    desk.window().settle();
    assert_eq!(desk.state().place, main);

    let variant = desk.app().controller.make_variant("Try").unwrap();
    assert!(desk.app().show_variant(variant));
    desk.window().settle();
    let first = desk.video(0);
    desk.point(json!({ "object": clip(first) }), "here");
    assert!(desk.app().state.pointing.at_clip(first).is_some());
    // Клип, которого в главной ветке нет: его поставили здесь.
    desk.window().seek(1.0);
    desk.app().state.select_clip(first);
    desk.window().press(Modifiers::CTRL, Key::B);
    let clips = desk.window().clips(TrackKind::Video);
    let newest = clips.iter().map(|own| own.id()).max_by_key(|id| id.value());
    let newest = json!({ "at": { "object": clip(newest.unwrap()) } });
    assert!(desk.app().show_variant(VariantId::MAIN));
    desk.window().settle();
    assert_eq!(desk.app().state.pointing.at_clip(first), None);
    let refusal = desk.refusal("window.point_at", newest);
    let reason = Some(reasons::WINDOW_OTHER_VARIANT);
    assert_eq!(refusal.reason.as_deref(), reason);
    let there: Place = serde_json::from_value(refusal.details["place"].clone()).unwrap();
    assert_eq!(there.variant, variant);
    desk.window().click("Show");
    assert_eq!(desk.app().controller.variant(), variant);
}

/// В библиотеке выбрана карточка, а человек нажал Show и сразу Delete: стёрт показанный маркер, карточка цела.
#[test]
fn delete_after_show_is_about_the_shown() {
    let mut desk = Desk::new();
    desk.run(EditorCommand::AddMarker { at: seconds(6.0) });
    let marker = desk.app().document().markers()[0].id();
    let source = desk.app().document().media_sources()[0].id();
    desk.app().state.choose_card(CardKey::Source(source));
    desk.point(
        json!({ "object": ObjectId::Marker(marker.value()) }),
        "here",
    );
    desk.window().click("Show");
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert!(desk.app().document().markers().is_empty(), "маркер цел");

    // Показана маска — стёрта она, а не клип под ней.
    let owner = desk.video(0);
    let edit = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::whole_picture(0.5),
    };
    desk.run(EditorCommand::EditClipMask { clip: owner, edit });
    let mask = desk.app().document().clip(owner).unwrap().masks().masks()[0].id();
    desk.app().state.mask_tool.close();
    desk.app().state.choose_card(CardKey::Source(source));
    let mask = ObjectId::Mask(mask.value());
    desk.point(json!({ "object": mask }), "here");
    desk.window().click("Show");
    desk.window().press(Modifiers::NONE, Key::Delete);
    let document = desk.app().document();
    assert!(document.clip(owner).unwrap().masks().masks().is_empty());
    assert!(document.media_source(source).is_some(), "стёрт материал");
}

/// На показанном клипе были выбраны нота или булавка. Показали клип целиком, и Delete — о нём, а не о них.
#[test]
fn delete_after_show_is_not_about_the_former_part() {
    let mut window = note_tests::window_with("Bell");
    let at = note_tests::place(&window, 2.1, 0);
    // Первый щелчок ставит ноту, второй её выбирает.
    for _ in 0..2 {
        window.click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    }
    assert_eq!(window.app().state.timeline.notes.selected().len(), 1);
    let sound = window.app().state.selection().clips()[0];
    let (pinned, shape) = pin_tests::with_a_chosen_pin();
    for (window, own) in [(window, sound), (pinned, shape)] {
        let mut desk = Desk::around(window);
        desk.point(json!({ "object": clip(own) }), "too loud");
        desk.window().click("Show");
        assert_eq!(desk.state().chosen.clips, [clip(own)]);
        assert_eq!(desk.state().open.pin, None);
        desk.window().press(Modifiers::NONE, Key::Delete);
        assert!(desk.app().document().clip(own).is_none(), "стёрта часть");
    }
}

/// Показали таблицу: булавка, выбранная на кадре раньше, под её Delete не попадает.
#[test]
fn delete_over_a_shown_table_is_not_about_the_pin() {
    let (window, shape) = pin_tests::with_a_chosen_pin();
    let mut desk = Desk::around(window);
    let table = places::people(&mut desk);
    let pins = pin_tests::places(desk.window(), shape);
    desk.app().state.choose_pin(shape, Some(pins[0].number));
    desk.point(json!({ "object": table }), "a name is missing");
    desk.window().click("Show");
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(
        pin_tests::places(desk.window(), shape),
        pins,
        "стёрта булавка"
    );
}

/// До кнопки дошли клавишей Tab: это не набор, и Enter её нажимает.
#[test]
fn show_answers_the_keyboard() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.point(json!({ "object": clip(first) }), "here");
    desk.window().harness.get_by_label("Show").focus();
    desk.window().settle();
    assert_eq!(desk.state().busy, None);
    desk.window().press(Modifiers::NONE, Key::Enter);
    assert_eq!(desk.state().chosen.clips, [clip(first)]);
}

/// Что случилось, пока кнопка прижата.
type Meanwhile<'a> = &'a dyn Fn(&mut Desk);

/// Кнопку прижали для одной подсветки, а отпустили уже над другой: прежняя погасла или пришла новая. Щелчок ни к чему не относится.
#[test]
fn a_button_answers_only_for_its_own_note() {
    let mut desk = Desk::new();
    let (first, second) = (desk.video(0), desk.video(1));
    // Ответа программа ждёт сколько угодно кадров, а долгое нажатие щелчком не считается вовсе.
    let context = desk.window().harness.ctx.clone();
    context.options_mut(|own| own.input_options.max_click_duration = f64::INFINITY);
    let grants = vec![grant(Right::ReadProject), grant(Right::ControlPlayback)];
    let other = desk.bench.guest("Other", grants);
    let newer = json!({ "at": { "object": clip(second) } });
    let act = |desk: &mut Desk| {
        let done = desk.bench.act(&other, "window.point_at", newer.clone());
        done.unwrap();
    };
    let fade = |desk: &mut Desk| desk.done("window.point_at", json!({ "at": "nothing" }));
    let stay = |desk: &mut Desk| desk.window().settle();
    // Какая кнопка прижата, что случилось под ней и засчитан ли щелчок.
    let changes: [(&str, Meanwhile<'_>, bool); 4] = [
        ("Show", &fade, false),
        ("Show", &act, false),
        ("Close the note", &act, false),
        ("Show", &stay, true),
    ];
    for (number, (button, change, is_counted)) in changes.into_iter().enumerate() {
        act(&mut desk);
        desk.point(json!({ "object": clip(first) }), "here");
        let pos = desk.window().harness.get_by_label(button).rect().center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        desk.window().harness.hover_at(pos);
        desk.window().harness.step();
        desk.window().harness.event(press(true));
        desk.window().harness.step();
        change(&mut desk);
        desk.window().harness.event(press(false));
        desk.window().settle();
        let chosen = desk.state().chosen.clips;
        assert_eq!(chosen.contains(&clip(first)), is_counted, "{number}");
        assert!(!chosen.contains(&clip(second)), "{number}");
        let pointing = &desk.app().state.pointing;
        assert!(pointing.at_clip(second).is_some(), "{number}");
    }
}

/// Длинному сообщению и длинной подписи хватает места обоим: ни одно не ложится на другое и не вытесняет его.
#[test]
fn a_message_and_a_note_share_the_bar() {
    let mut desk = Desk::new();
    desk.window()
        .harness
        .set_size(egui::Vec2::new(1360.0, 780.0));
    let first = desk.video(0);
    desk.point(json!({ "object": clip(first) }), &"too bright ".repeat(15));
    let long = "Nothing was taken from the variant. ".repeat(8);
    desk.app().state.notify(long.clone());
    desk.window().settle();
    let harness = &desk.window().harness;
    let place = |words: &str| harness.get_by_label_contains(words).rect();
    let [message, note] = ["Nothing was taken", "Helper points at"].map(place);
    assert!(message.right() < note.left(), "{message} {note}");
    assert!(message.width() > 200.0 && note.width() > 200.0);
    desk.window().click("Show");
    assert_eq!(desk.state().chosen.clips, [clip(first)]);
}

/// Пока кнопку держали, слева погасло сообщение, и полоса перестроилась: щелчок всё равно засчитан.
#[test]
fn a_fading_message_does_not_steal_the_click() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.app().state.notify("Saved.");
    desk.point(json!({ "object": clip(first) }), "here");
    let harness = &mut desk.window().harness;
    let pos = harness.get_by_label("Show").rect().center();
    harness.hover_at(pos);
    harness.step();
    for pressed in [true, false] {
        desk.window().harness.event(Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        desk.window().harness.step();
        desk.app().state.last_notice = None;
        desk.window().harness.step();
    }
    assert_eq!(desk.state().chosen.clips, [clip(first)]);
}

/// Пропавшее, не то и слишком длинное — разные отказы, и прежняя подсветка на месте.
#[test]
fn what_cannot_be_pointed_at_is_refused_with_the_reason() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.point(json!({ "object": clip(first) }), "one");
    let track = desk.app().document().tracks()[0].id().value();
    for (at, reason) in [
        (
            json!({ "object": ObjectId::Clip(9_999) }),
            language::CLIP_NOT_FOUND,
        ),
        (
            json!({ "object": ObjectId::Marker(9_999) }),
            language::MARKER_NOT_FOUND,
        ),
        (
            json!({ "object": ObjectId::Effect(9_999) }),
            language::EFFECT_NOT_FOUND,
        ),
        (
            json!({ "object": ObjectId::Track(track) }),
            reasons::WINDOW_CANNOT_POINT,
        ),
        (
            json!({ "span": { "from": "2s", "to": "2s" } }),
            language::RANGE_EMPTY,
        ),
        (
            json!({ "span": { "from": "2s", "to": "9s" } }),
            language::VALUE_OUT_OF_RANGE,
        ),
        (
            json!({ "words": { "from": "1s", "to": "2s" } }),
            reasons::SPEECH_NOT_HEARD,
        ),
    ] {
        assert_eq!(
            desk.refused("window.point_at", json!({ "at": at })),
            reason,
            "{at}"
        );
    }
    let long = json!({ "at": { "object": clip(first) }, "why": "a".repeat(201) });
    let refusal = desk.refusal("window.point_at", long);
    assert_eq!(refusal.field.as_deref(), Some("why"));
    // Слова программы — одна строка: переносы не разрывают полосу.
    let lines = json!({ "at": { "object": clip(first) }, "why": " one\n\ttwo " });
    desk.done("window.point_at", lines);
    assert!(desk.reads(": one two"));
    assert!(desk.app().state.pointing.at_clip(first).is_some());
}

/// Указать можно и под рукой: жест, набор и вопрос на месте, а подсветка появилась.
#[test]
fn pointing_disturbs_nothing() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.app().state.select_clip(first);
    desk.window().press(Modifiers::SHIFT, Key::C);
    let before = uncounted(desk.state());
    assert!(before.busy.is_some());
    desk.point(json!({ "object": clip(first) }), "nice crop");
    assert_eq!(uncounted(desk.state()), before);
    assert!(desk.app().controller.gesture_active(), "обрезку приняли");
}
