//! Ключ зовут по времени от начала клипа. Одинаковые ключи различить нечем: переехали они — и какой из них выбирали, уже не сказать.
//! Тогда выбор кончается, и Delete не стирает ни один из них и не клип под ними.
use crate::{
    app::editing_tests::{PRIMARY, Window, seconds},
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter, TimeShift},
        time::Time,
    },
    state::last_choice::LastChoice,
};
use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::Queryable as _;

const NONE: Modifiers = Modifiers::NONE;
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

fn run(window: &mut Window, command: EditorCommand) {
    let action = EditorAction::Command(command);
    window.app().apply_actions(vec![action]);
    window.settle();
}

/// Ролик с этими ключами непрозрачности: мгновение и значение. Ряды раскрыты, щёлкнули по ключу `chosen`.
fn with_keys(keys: &[(f64, f32)], chosen: f64) -> (Window, ClipId) {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    for (at, value) in keys {
        set_key(&mut window, clip, *at, *value);
    }
    window.click("Show keyframe lanes");
    let label = format!("Keyframe: Opacity at {chosen:.2} s");
    let named = window.harness.get_all_by_label_contains(&label);
    let places = named.map(|node| node.rect().center());
    let on_key: Pos2 = places.max_by(|one, two| one.y.total_cmp(&two.y)).unwrap();
    window.click_at(on_key, PRIMARY, NONE);
    assert_eq!(window.app().state.last_choice(), LastChoice::Keys);
    (window, clip)
}

fn set_key(window: &mut Window, clip: ClipId, at: f64, value: f32) {
    let parameter = OPACITY;
    let (at, value) = (seconds(at), value.into());
    run(
        window,
        EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at,
            value,
        },
    );
}

fn key_times(window: &mut Window, clip: ClipId) -> Vec<Time> {
    let clip = window.app().document().clip(clip).expect("стёрт клип");
    let track = clip.keyframe_track(OPACITY);
    let keys = track.map(|track| track.keys()).unwrap_or_default();
    keys.iter().map(|key| key.at).collect()
}

/// Сдвигает названные ключи, как это сделала бы другая программа.
fn shift(window: &mut Window, clip: ClipId, times: &[f64], from: f64, to: f64) {
    let keys = times.iter().map(|at| (OPACITY, seconds(*at))).collect();
    let by = TimeShift::between(seconds(from), seconds(to));
    run(window, EditorCommand::MoveClipKeyframes { clip, keys, by });
}

const TWINS: [(f64, f32); 2] = [(2.0, 40.0), (3.0, 40.0)];

#[test]
fn equal_keys_moved_under_the_choice_are_not_deleted() {
    // Выбрали первый, оба уехали влево на шаг; выбрали второй, оба уехали вправо.
    for (chosen, to) in [(2.0, 1.0), (3.0, 4.0)] {
        let (mut window, clip) = with_keys(&TWINS, chosen);
        shift(&mut window, clip, &[2.0, 3.0], chosen, to);
        let stood = key_times(&mut window, clip);
        assert_eq!(stood.len(), 2);
        window.press(NONE, Key::Delete);
        assert_eq!(key_times(&mut window, clip), stood, "выбирали {chosen}");
    }
}

/// Одинаковый ключ пропал с места: может быть, это и был выбранный, а на его время переехал сосед.
#[test]
fn a_twin_that_left_ends_the_choice() {
    let (mut window, clip) = with_keys(&TWINS, 2.0);
    let parameter = OPACITY;
    let at = seconds(3.0);
    let removal = EditorCommand::DeleteClipKeyframe {
        clip,
        parameter,
        at,
    };
    run(&mut window, removal);
    let stood = key_times(&mut window, clip);
    window.press(NONE, Key::Delete);
    assert_eq!(key_times(&mut window, clip), stood);
}

/// Выбранный стоит там же, и спутать его не с чем: сосед другого значения уехал, такой же поставили рядом. Стирают выбранный.
#[test]
fn a_key_that_cannot_be_confused_stays_chosen() {
    /// Название дороги, исходные ключи и то, что с ними сделали.
    type Road = (&'static str, [(f64, f32); 2], fn(&mut Window, ClipId));
    let others: [Road; 2] = [
        (
            "уехал непохожий",
            [(2.0, 40.0), (3.0, 90.0)],
            |window, clip| {
                shift(window, clip, &[3.0], 3.0, 4.0);
            },
        ),
        (
            "поставили такой же",
            TWINS,
            |window, clip| {
                set_key(window, clip, 5.0, 40.0);
            },
        ),
    ];
    for (road, keys, change) in others {
        let (mut window, clip) = with_keys(&keys, 2.0);
        change(&mut window, clip);
        let mut stood = key_times(&mut window, clip);
        window.press(NONE, Key::Delete);
        stood.retain(|at| *at != seconds(2.0));
        assert_eq!(key_times(&mut window, clip), stood, "{road}");
    }
}
