//! Выбор программой: видно его человеку сразу, а клавиши человека остаются при нём.
use super::*;
use crate::{
    editor::CompoundEdit,
    model::{
        keyframe::{KeyframeParameter, StyleParameter},
        project::LinkPolicy,
        time::TimeRange,
    },
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use kernel::reasons;
use operations::reasons as language;
use protocol::{Place, Sequence, VariantId, window::ChosenKey};

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

/// Рука щёлкнула по клипу, а потом то же самое выбрала программа: снимок один и тот же, и свойства в инспекторе те же.
#[test]
fn a_click_and_a_wish_give_the_same_picture() {
    let mut desk = Desk::new();
    let at = desk.window().point_at(6.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    let by_hand = desk.state();
    assert_eq!(by_hand.chosen.clips.len(), 2, "картинка и её звук");

    desk.select(WindowChoice::Nothing);
    assert_eq!(desk.state().chosen, Default::default());
    assert!(desk.app().state.selection().clips().is_empty());
    desk.select(WindowChoice::Clips(by_hand.chosen.clips.clone()));
    assert_eq!(uncounted(desk.state()), uncounted(by_hand));

    // Отрезок: клавишей и просьбой.
    desk.window().seek(1.0);
    desk.window().press(Modifiers::NONE, Key::I);
    desk.window().seek(3.0);
    desk.window().press(Modifiers::NONE, Key::O);
    let by_hand = desk.state();
    assert!(by_hand.range.is_some());
    desk.done("window.range", json!({ "choose": "nothing" }));
    assert_eq!(desk.state().range, None);
    desk.done(
        "window.range",
        json!({ "choose": { "span": by_hand.range } }),
    );
    assert_eq!(uncounted(desk.state()), uncounted(by_hand));
}

/// Маркер, переход и ключи выбираются по одному роду за раз, и прежний выбор снимается.
#[test]
fn one_kind_is_chosen_at_a_time() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.run(EditorCommand::AddMarker { at: seconds(2.0) });
    desk.run(EditorCommand::SetClipKeyframe {
        clip: first,
        parameter: OPACITY,
        at: seconds(1.0),
        value: 40.0.into(),
    });
    let marker = desk.app().document().markers()[0].id();
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    desk.select(WindowChoice::Marker(ObjectId::Marker(marker.value())));
    let chosen = desk.state().chosen;
    assert_eq!(chosen.marker, Some(ObjectId::Marker(marker.value())));
    assert!(chosen.clips.is_empty());

    let key = ChosenKey {
        clip: clip(first),
        knob: json!("opacity"),
        at: "1s".to_owned(),
    };
    desk.select(WindowChoice::Keys(vec![key.clone()]));
    let chosen = desk.state().chosen;
    assert_eq!(chosen.keys, std::slice::from_ref(&key));
    assert_eq!((chosen.marker, chosen.clips), (None, vec![clip(first)]));
    assert!(
        desk.app().state.timeline.keys.is_open(),
        "выбранного не видно"
    );

    // Названного в эту минуту ключа нет, а прежний выбор от отказа не меняется.
    let missing = ChosenKey {
        at: "2s".to_owned(),
        ..key.clone()
    };
    let input = json!({ "choose": { "keys": [missing] } });
    assert_eq!(
        desk.refused("window.select", input),
        language::KEY_NOT_FOUND
    );
    let second = desk.video(1);
    let stranger = ChosenKey {
        clip: clip(second),
        ..key.clone()
    };
    let input = json!({ "choose": { "keys": [key, stranger] } });
    let refusal = desk.refusal("window.select", input);
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::WINDOW_SEVERAL_CLIPS)
    );
    assert_eq!(refusal.field.as_deref(), Some("choose.keys[1].clip"));
    assert_eq!(desk.state().chosen.keys.len(), 1);
}

/// Программа выбрала другое — Delete человека стирает то, что выбирал он сам. А стёр он своё — чужого клавиша не тронет, пока он
/// не щёлкнет.
#[test]
fn a_choice_of_a_program_never_moves_the_delete_of_the_person() {
    let mut desk = Desk::new();
    let at = desk.window().point_at(6.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    let (first, second) = (desk.video(0), desk.video(1));
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    assert_eq!(desk.state().chosen.clips, [clip(first)]);
    let told = desk.notice();
    assert!(told.contains("Helper"), "кто выбрал, не сказано: {told}");

    desk.window().press(Modifiers::NONE, Key::Delete);
    let left = desk.window().video(0);
    assert_eq!((desk.count(TrackKind::Video), left), (1, first));
    assert_ne!(first, second);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 1, "стёрли выбранное не им");
    let told = desk.notice();
    assert!(told.contains("Nothing deleted"), "{told}");

    // Щёлкнул сам — теперь это его выбор.
    let at = desk.window().point_at(2.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 0);
}

/// Человек ничего не выбирал: ни Delete, ни Shift+Delete чужого выбора не стирают. А выбрал сам клавишей — стирают.
#[test]
fn what_only_a_program_chose_is_never_deleted_by_a_key() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    for (modifiers, key) in [
        (Modifiers::NONE, Key::Delete),
        (Modifiers::NONE, Key::Backspace),
        (Modifiers::SHIFT, Key::Delete),
    ] {
        desk.select(WindowChoice::Clips(vec![clip(first)]));
        desk.window().press(modifiers, key);
        assert_eq!(desk.count(TrackKind::Video), 2, "{modifiers:?} {key:?}");
        desk.done(
            "window.range",
            json!({ "choose": { "span": { "from": "1s", "to": "2s" } } }),
        );
        desk.window().press(modifiers, key);
        assert_eq!(desk.count(TrackKind::Video), 2, "{modifiers:?} {key:?}");
    }
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    desk.window().press(Modifiers::CTRL, Key::A);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 0);
}

/// Программа выбрала ровно то же, что человек: держать нечего, и лишних слов нет.
#[test]
fn the_same_choice_says_nothing() {
    let mut desk = Desk::new();
    let at = desk.window().point_at(6.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    let chosen = desk.state().chosen.clips;
    desk.app().state.last_notice = None;
    desk.select(WindowChoice::Clips(chosen));
    assert_eq!(desk.notice(), "");
    assert!(desk.app().state.delete_hold().is_none());
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 1);
}

/// Клип в другом монтаже, в другой ветке, пропавший и вовсе не клип — четыре разных отказа, и каждый говорит, как быть.
#[test]
fn what_is_not_here_is_refused_with_the_reason() {
    let mut desk = Desk::new();
    let folded = desk.window().video(1);
    desk.run(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![folded],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    desk.app().state.select_nothing();
    let choose = |object: ObjectId| json!({ "choose": { "clips": [object] } });
    let refusal = desk.refusal("window.select", choose(clip(folded)));
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::WINDOW_OTHER_MONTAGE)
    );
    let there: Place = serde_json::from_value(refusal.details["place"].clone()).unwrap();
    assert!(matches!(there.sequence, Sequence::Compound(_)));
    // Место из отказа годится как есть.
    desk.done("window.show", json!({ "place": there }));
    desk.select(WindowChoice::Clips(vec![clip(folded)]));
    assert_eq!(desk.state().chosen.clips, [clip(folded)]);
    let main = Place::root(VariantId::MAIN);
    desk.done("window.show", json!({ "place": main }));

    // Клип, которого в главной ветке нет: его поставили в другой.
    let app = desk.app();
    let variant = app.controller.make_variant("Try").unwrap();
    assert!(app.show_variant(variant));
    desk.window().settle();
    desk.window().seek(1.0);
    desk.window().press(Modifiers::CTRL, Key::B);
    let ids = desk.window().clips(TrackKind::Video);
    let newest = ids.iter().map(|own| own.id()).max_by_key(|id| id.value());
    let newest = newest.unwrap();
    assert!(desk.app().show_variant(VariantId::MAIN));
    desk.window().settle();
    let refusal = desk.refusal("window.select", choose(clip(newest)));
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::WINDOW_OTHER_VARIANT)
    );
    let there: Place = serde_json::from_value(refusal.details["place"].clone()).unwrap();
    assert_eq!(there.variant, variant);

    let gone = desk.refused("window.select", choose(ObjectId::Clip(9_999)));
    assert_eq!(gone, language::CLIP_NOT_FOUND);
    let marker = json!({ "choose": { "marker": ObjectId::Marker(9_999) } });
    assert_eq!(
        desk.refused("window.select", marker),
        language::MARKER_NOT_FOUND
    );
    let transition = json!({ "choose": { "transition": ObjectId::Transition(9_999) } });
    let gone = desk.refused("window.select", transition);
    assert_eq!(gone, language::TRANSITION_NOT_FOUND);
    let nobody = json!({ "choose": { "clips": [] } });
    assert_eq!(
        desk.refused("window.select", nobody),
        language::VALUE_WRONG_LENGTH
    );
    assert_eq!(
        desk.state().chosen,
        Default::default(),
        "отказ что-то выбрал"
    );
}

/// Цель осталась в другой ветке: там клип под тем же номером, но клавиша его не тронет.
#[test]
fn delete_does_not_follow_the_person_into_a_variant_opened_by_a_program() {
    let mut desk = Desk::new();
    let at = desk.window().point_at(6.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    let variant = desk.app().controller.make_variant("Try").unwrap();
    desk.window().settle();
    desk.done("window.show", json!({ "place": Place::root(variant) }));
    assert_eq!(desk.app().controller.variant(), variant);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 2, "стёрли в чужой ветке");
    // Вернулись туда, где он выбирал, — и клавиша снова действует на его выбор.
    desk.done(
        "window.show",
        json!({ "place": Place::root(VariantId::MAIN) }),
    );
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 1);
}

/// Переход выбирают по имени, и клипы при этом выбранными быть перестают.
#[test]
fn a_transition_is_chosen_by_its_name() {
    let mut desk = Desk::new();
    let second = desk.video(1);
    desk.app().state.select_clip(second);
    desk.app()
        .add_library_transition(crate::test_support::knob("wipe"));
    desk.window().settle();
    let joined = desk.app().document().transitions()[0].id();
    desk.app().state.select_nothing();
    desk.select(WindowChoice::Clips(vec![clip(second)]));
    let name = ObjectId::Transition(joined.value());
    desk.select(WindowChoice::Transition(name.clone()));
    let chosen = desk.state().chosen;
    assert_eq!((chosen.transition, chosen.clips), (Some(name), Vec::new()));
    assert_eq!(desk.app().state.selection().transition(), Some(joined));
    let wrong = json!({ "choose": { "transition": clip(second) } });
    assert_eq!(
        desk.refused("window.select", wrong),
        language::OBJECT_WRONG_KIND
    );
}

/// Ctrl+X: система присылает его не клавишей, а готовым «вырезать».
fn cut(desk: &mut Desk) {
    desk.window().harness.event(egui::Event::Cut);
    desk.window().settle();
}

/// Ctrl+X берёт в буфер то, что выбирал человек, а не то, что выбрала программа.
#[test]
fn a_cut_takes_what_the_person_chose() {
    let mut desk = Desk::new();
    let (first, second) = (desk.video(0), desk.video(1));
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    cut(&mut desk);
    assert!(desk.app().clipboard.is_none(), "в буфере чужой выбор");
    assert_eq!(desk.count(TrackKind::Video), 2);

    let at = desk.window().point_at(6.0);
    desk.window()
        .click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
    let own = desk.app().state.selection().clips().to_vec();
    assert!(own.contains(&second) && !own.contains(&first));
    let own = desk.app().document().copy_clip_fragment(&own).unwrap();
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    cut(&mut desk);
    assert_eq!(desk.app().clipboard, Some(own));
    assert_eq!(desk.count(TrackKind::Video), 1);
}

/// Отрезок времени на месте стёртого не кончается: второй Delete под чужим выбором нового куска не вырезает.
#[test]
fn a_stretch_of_the_person_is_deleted_once() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    let stretch = TimeRange::new(seconds(1.0), seconds(2.0)).unwrap();
    desk.app().state.select_range(stretch);
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    desk.window().press(Modifiers::SHIFT, Key::Delete);
    let left = desk.app().document().content_duration();
    assert_eq!(left, seconds(7.0));
    desk.window().press(Modifiers::SHIFT, Key::Delete);
    assert_eq!(desk.app().document().content_duration(), left);
    assert!(desk.notice().contains("Nothing deleted"));
}

/// Человек щёлкнул по заголовку в инспекторе: сам он ничего не выбирал, но выбор программы видел, и Delete относится к нему.
#[test]
fn any_click_gives_the_delete_back_to_the_screen() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.select(WindowChoice::Clips(vec![clip(first)]));
    assert!(desk.app().state.delete_hold().is_some());
    let title = desk.window().harness.get_by_label("Layout").rect();
    desk.window().click_at(
        title.center(),
        egui::PointerButton::Primary,
        Modifiers::NONE,
    );
    assert_eq!(desk.state().chosen.clips, [clip(first)]);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 1);
    assert_ne!(desk.video(0), first);
}
