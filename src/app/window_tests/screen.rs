//! Что на экране и что слышно: программа читает то же, что видит человек, и отличает принятое от посчитанного и показанного.
use super::*;
use crate::{
    app::{
        cutout_desk::tests::makes,
        object_desk::tests::{click, is_shown, middle, ready, start_picking},
        scope_desk::tests::{show_pictures, wait, window as window_on_gpu},
    },
    engine::{mask_making::fake::MakingProgress, to_media_time},
    model::sound_care::VoiceCare,
    session::services::media::fake::VoiceAnswer,
};
use egui::{Event, Modifiers, PointerButton};
use media_engine::{
    audio::{Loudness, SoundLevels, TrackLevel},
    error::EngineError,
    render::{FrameRenderer, RenderPace},
    stacks::Lack,
};
use protocol::{DocumentState, Place, Read, Revision, VariantId};
use std::collections::BTreeSet;

impl Desk {
    fn read(&self, query: &str) -> Value {
        self.read_with(query, json!({}))
    }

    fn read_with(&self, query: &str, input: Value) -> Value {
        let read = Read {
            query: query.to_owned(),
            input,
            place: Place::root(VariantId::MAIN),
            state: DocumentState::Confirmed,
            at: None,
            page: None,
        };
        self.client.read(read).unwrap().items
    }

    fn shown(&self) -> Value {
        self.read("preview.shown")
    }

    /// Правка чужой программы: первый клип бледнеет.
    fn fade(&mut self, opacity: f64) -> Revision {
        let clip = clip(self.video(0));
        let revision = self.client.situation().unwrap().revision;
        let edit = self
            .client
            .edit(Place::root(VariantId::MAIN), revision)
            .command(
                "clip.set_look",
                json!({ "clip": clip, "look": { "opacity": opacity } }),
            );
        let receipt = self.bench.while_it_lives(|| edit.send().unwrap());
        receipt.revision
    }
}

/// Правку приняли, кадр ещё старый; кадр посчитан, а на экране прежний; окно ушло в показ — и только тогда на экране новый.
#[test]
fn accepted_counted_and_shown_are_three_different_things() {
    let mut desk = Desk::new();
    desk.window().settle();
    assert_eq!(
        desk.shown()["on_screen"],
        Value::Null,
        "окно ещё не показывали"
    );
    desk.app().window_reached_screen();
    let before = desk.shown();
    let first = before["on_screen"].clone();
    assert_eq!(before["is_current"], true, "{before:#}");
    assert_eq!(before["status"], "ready");
    assert_eq!(before["awaits"], json!([]));
    assert_eq!(first["shows"], "document");
    assert!(first["frame"].as_str().unwrap().starts_with("frame:"));

    // Кадры не приходят: версия уже новая, а картинка прежняя.
    desk.app().fake_playback().state().delivers_frames = false;
    let revision = desk.fade(50.0);
    desk.window().settle();
    desk.app().window_reached_screen();
    let waiting = desk.shown();
    assert_eq!(waiting["accepted"]["revision"], json!(revision));
    assert_eq!(waiting["on_screen"]["frame"], first["frame"]);
    assert_eq!(waiting["on_screen"]["revision"], first["revision"]);
    assert_eq!(waiting["is_current"], false);
    assert_eq!(waiting["awaits"], json!(["frame"]));
    assert_eq!(waiting["draft_because"], json!(["smaller", "waits"]));
    assert_ne!(waiting["status"], "ready");

    // Кадр посчитан, но система показа окна с ним ещё не взяла.
    desk.app().fake_playback().state().delivers_frames = true;
    desk.window().settle();
    let counted = desk.shown();
    assert_eq!(counted["drawn"]["revision"], json!(revision));
    assert_eq!(counted["on_screen"]["frame"], first["frame"]);
    assert_eq!(counted["is_current"], false);

    desk.app().window_reached_screen();
    let shown = desk.shown();
    assert_eq!(shown["on_screen"]["frame"], counted["drawn"]["frame"]);
    assert_eq!(shown["on_screen"]["revision"], json!(revision));
    assert_eq!(shown["is_current"], true);
}

/// Маркер картинки не меняет: версия выросла, кадр прежний, и он по-прежнему тот, что нужен.
#[test]
fn an_edit_that_changes_nothing_on_the_picture_asks_for_no_frame() {
    let mut desk = Desk::new();
    desk.window().settle();
    desk.app().window_reached_screen();
    let before = desk.shown();
    let at = desk.app().state.player.playhead();
    desk.run(EditorCommand::AddMarker { at });
    desk.app().window_reached_screen();
    let after = desk.shown();
    assert_ne!(
        after["accepted"]["revision"],
        before["accepted"]["revision"]
    );
    assert_eq!(after["on_screen"]["frame"], before["on_screen"]["frame"]);
    assert_eq!(after["is_current"], true);
}

/// Клип ведут рукой: на экране проба, а не документ, и версия документа при этом прежняя.
#[test]
fn an_attempt_under_the_hand_is_not_the_document() {
    let mut desk = Desk::new();
    // Магнит вернул бы единственный клип на место, и картинка бы не изменилась.
    desk.app().state.timeline.toggle_main_magnet();
    let at = desk.window().point_at(6.0);
    let harness = &mut desk.window().harness;
    harness.event(Event::PointerMoved(at));
    harness.step();
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    // Первое движение начинает жест, второе уже ведёт клип.
    for right in [30.0, 60.0] {
        harness.event(Event::PointerMoved(at + egui::vec2(right, 0.0)));
        harness.step();
    }
    desk.window().settle();
    assert!(desk.app().controller.gesture_active(), "клип не поехал");
    desk.app().window_reached_screen();
    let shown = desk.shown();
    let revision = desk.client.situation().unwrap().revision;
    assert_eq!(shown["accepted"]["shows"], "attempt");
    assert_eq!(shown["accepted"]["revision"], json!(revision));
    assert_eq!(shown["on_screen"]["shows"], "attempt");
    let because = shown["draft_because"].as_array().unwrap();
    assert!(because.contains(&json!("not_the_document")), "{shown:#}");
}

/// Облегчённый кадр черновой, и причина названа.
#[test]
fn a_light_frame_says_so() {
    let mut desk = Desk::new();
    desk.app().fake_playback().state().is_rough = true;
    desk.window().seek(1.0);
    desk.app().window_reached_screen();
    let shown = desk.shown();
    assert_eq!(shown["on_screen"]["at"], "1s");
    assert_eq!(shown["draft_because"], json!(["light_copies", "smaller"]));
}

/// Программа читает те же числа, что стоят в микшере и под просмотром.
#[test]
fn a_program_hears_what_the_meters_show() {
    let mut desk = Desk::new();
    desk.window().click("Mixer");
    let track = desk.bench.window.clips(TrackKind::Audio);
    assert!(!track.is_empty(), "в монтаже есть звук");
    let track = desk
        .app()
        .controller
        .document()
        .tracks()
        .iter()
        .find(|track| track.kind() == TrackKind::Audio)
        .map(|track| track.id().value())
        .unwrap();
    desk.app().fake_playback().state().levels = SoundLevels {
        output: [0.5, 0.25],
        reduction_db: 1.5,
        loudness: Loudness {
            short_term: Some(-13.25),
            integrated: Some(-14.5),
        },
        tracks: vec![TrackLevel {
            track,
            peaks: [0.125, 0.0625],
        }],
    };
    desk.done("player.play", json!({}));
    desk.window().settle();
    let told = desk.read("player.levels");
    assert_eq!(told["is_playing"], true);
    assert_eq!(told["peaks"], json!([0.5, 0.25]));
    assert_eq!(told["reduction_db"], 1.5);
    assert_eq!(told["short_term_lufs"], -13.25);
    assert_eq!(told["integrated_lufs"], -14.5);
    assert_eq!(
        told["tracks"],
        json!([{ "track": format!("track:{track}"), "peaks": [0.125, 0.0625] }])
    );
    assert!(desk.is_shown("−14.5 LUFS"), "человек видит то же число");
}

/// Приборы человека и числа программы — об одном кадре: монтаж окна рисуют один раз для него и один раз для неё, а доли сходятся точно.
#[test]
fn a_program_counts_what_the_scopes_show() {
    let mut window = window_on_gpu();
    let card = crate::session::works::fake::card();
    let gpu = card.0.clone();
    // Дальше окно делится видеокартой само, как делится ею с каждой программой.
    window.app().card = Some(card);
    let mut desk = Desk::around(window);
    let revision = desk.client.situation().unwrap().revision;
    let place = Place::root(VariantId::MAIN);
    let edit = desk.client.edit(place, revision).command(
        "clip.connect",
        json!({ "new": {
            "name": "Белый",
            "content": { "shape": { "kind": "rectangle", "values": {
                "width": 700, "height": 500, "fill_color": { "color": [1.0, 1.0, 1.0, 1.0] } } } },
            "timeline": { "start": "0s", "end": "4s" },
        } }),
    );
    desk.bench.while_it_lives(|| edit.send().unwrap());
    desk.window().seek(1.0);

    // Тот же монтаж и тот же рисовальщик, что у проигрывателя окна.
    let (montage, size) = desk.app().playback.document_montage().unwrap();
    let montage = montage.clone();
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let shown = renderer.render(&montage, to_media_time(seconds(1.0)), size);
    show_pictures(desk.window(), shown.unwrap().texture, Vec::new());
    desk.window().click("Scopes");
    wait(desk.window(), |scopes| scopes.shown.lost.is_some());
    let lost = desk.app().state.scopes.shown.lost.unwrap();
    assert!(lost.burnt > 0.05 && lost.crushed > 0.5, "{lost:?}");

    let input = json!({
        "at": "1s",
        "within": { "width": size.width, "height": size.height },
    });
    let told = desk.read_with("color.scopes", input);
    let number = |field: &str| told[field].as_f64().unwrap() as f32;
    assert_eq!(
        (number("burnt"), number("crushed")),
        (lost.burnt, lost.crushed)
    );
}

/// Сообщение внизу окна программа читает теми же словами, а без права на содержимое знает только, что оно есть.
#[test]
fn a_program_reads_the_notice_the_person_sees() {
    let mut desk = Desk::new();
    desk.app().state.notify("Exported Отпуск.mp4");
    desk.window().harness.step();
    assert!(desk.reads("Exported Отпуск.mp4"));
    let told = desk.read("window.notice");
    assert_eq!(
        told,
        json!({ "is_shown": true, "text": "Exported Отпуск.mp4", "detail": null })
    );
    let stranger = desk
        .bench
        .guest("Stranger", vec![grant(Right::ReadProject)]);
    desk.client = stranger;
    let told = desk.read("window.notice");
    assert_eq!(
        told,
        json!({ "is_shown": true, "text": null, "detail": null })
    );
}

/// За закрытой дверью о показе никому не рассказывают, и лишней работы нет.
#[test]
fn nobody_is_told_behind_a_closed_door() {
    let mut window = Window::new();
    window.settle();
    window.app().window_reached_screen();
    assert!(window.app().screen_teller.desk().is_empty());
}

/// Кадру не хватило маски, а физика в нём сорвалась. Маску уже сделали и монтаж сменили, но на экране та же картинка, и причины у неё те
/// же. Уходят они вместе с ней.
#[test]
fn a_frame_remembers_what_it_lacked() {
    let mut desk = Desk::new();
    desk.app().fake_playback().state().lacking = BTreeSet::from([Lack::ObjectMask, Lack::Physics]);
    desk.window().seek(1.0);
    desk.app().window_reached_screen();
    let shown = desk.shown();
    let reasons = json!(["object_mask", "physics"]);
    assert_eq!(shown["on_screen"]["lacking"], reasons);
    // Маска ещё придёт, а сорвавшийся расчёт сам не вернётся.
    assert_eq!(shown["awaits"], json!(["object_mask"]));
    assert_eq!(
        shown["draft_because"],
        json!(["smaller", "waits", "physics_failed"])
    );

    desk.app().fake_playback().state().lacking.clear();
    desk.app().fake_playback().state().delivers_frames = false;
    desk.fade(50.0);
    desk.window().settle();
    desk.app().window_reached_screen();
    let old = desk.shown();
    assert_eq!(old["is_current"], false);
    assert_eq!(old["on_screen"]["lacking"], reasons, "картинка прежняя");

    desk.app().fake_playback().state().delivers_frames = true;
    desk.window().settle();
    assert_eq!(desk.shown()["drawn"]["lacking"], json!([]));
    assert_eq!(desk.shown()["on_screen"]["lacking"], reasons);
    desk.app().window_reached_screen();
    let new = desk.shown();
    assert_eq!(new["on_screen"]["lacking"], json!([]));
    assert_eq!(new["awaits"], json!([]));
    assert_eq!(new["draft_because"], json!(["smaller"]));
}

/// На кадре нет маски. Пока служба её вырезает, программа слышит, что маска придёт; не вышло — на кадре её всё так же нет, а ждать уже нечего. Попросил человек ещё раз —
/// снова ждут.
#[test]
fn a_mask_is_awaited_only_while_somebody_cuts_it() {
    let (mut window, _) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    window.app().fake_playback().state().lacking = BTreeSet::from([Lack::ObjectMask]);
    let mut desk = Desk::around(window);
    let told = |desk: &mut Desk| {
        desk.window().settle();
        desk.app().window_reached_screen();
        desk.app().tell_screen();
        let shown = desk.shown();
        [&shown["on_screen"]["lacking"], &shown["awaits"]].map(Value::clone)
    };
    let mask = || json!(["object_mask"]);
    makes(desk.window(), MakingProgress::Working(0.3), "Cutting out");
    desk.window().seek(1.0);
    assert_eq!(told(&mut desk), [mask(), mask()]);

    let failed = MakingProgress::Failed(EngineError::NothingToTrack);
    makes(desk.window(), failed, "The object was not found");
    assert_eq!(told(&mut desk), [mask(), json!([])]);

    desk.app().fake_masks.state().progress = Some(MakingProgress::Working(0.3));
    desk.window().click("Try again");
    let again = |window: &mut Window| is_shown(window, "Cutting out");
    desk.window().wait_until("новой попытки", again);
    assert_eq!(told(&mut desk), [mask(), mask()]);
}

/// Голос лежит внутри составного клипа, и монтаж играют. Чего ждать, известно под каждым кадром, а документ ради этого не обходят: он нужен, только когда его поправили.
#[test]
fn frames_do_not_search_the_montage_for_voices() {
    use crate::engine::voice_cleaning::SEARCHES;
    let mut desk = Desk::new();
    let voices = desk.app().fake_voices.clone();
    voices.answer(VoiceAnswer::Stuck(0.5));
    let voice = desk.bench.window.clips(TrackKind::Audio)[0].id();
    let care = VoiceCare::default().with_cleaning(100.0);
    desk.run(EditorCommand::SetClipVoiceCare { clip: voice, care });
    let fold = crate::editor::CompoundEdit::Fold {
        clips: vec![voice],
        links: crate::model::project::LinkPolicy::IgnoreLinks,
        center: None,
    };
    desk.run(EditorCommand::Compound(fold));
    desk.window().seek(1.0);
    desk.app().window_reached_screen();
    desk.app().tell_screen();
    assert_eq!(desk.shown()["awaits"], json!(["clean_voice"]));
    SEARCHES.set(0);
    for _ in 0..40 {
        desk.window().harness.step();
        desk.app().window_reached_screen();
        desk.app().tell_screen();
    }
    assert_eq!(SEARCHES.get(), 0, "документ обошли под кадром");
    assert_eq!(desk.shown()["awaits"], json!(["clean_voice"]));
}

/// Голос под плейхедом ещё чистят, и программа слышит об этом то же, что человек видит в инспекторе. Вычистили — ждать нечего. Не вышло — тоже нечего: сама служба второй
/// раз не возьмётся, и вместо ожидания названа причина.
#[test]
fn a_voice_is_awaited_only_while_it_is_being_cleaned() {
    let mut desk = Desk::new();
    let voices = desk.app().fake_voices.clone();
    voices.answer(VoiceAnswer::Stuck(0.5));
    let voice = desk.bench.window.clips(TrackKind::Audio)[0].id();
    let care = VoiceCare::default().with_cleaning(100.0);
    let cleans = |desk: &mut Desk, care| {
        desk.run(EditorCommand::SetClipVoiceCare { clip: voice, care });
        desk.window().seek(1.0);
    };
    let told = |desk: &mut Desk| {
        desk.app().window_reached_screen();
        desk.app().tell_screen();
        let shown = desk.shown();
        [&shown["awaits"], &shown["failed_voices"]].map(Value::clone)
    };
    let begins = |desk: &mut Desk, times: usize| {
        let voices = voices.clone();
        desk.window()
            .wait_until("очистки", move |_| voices.asked().len() == times);
    };
    cleans(&mut desk, care);
    begins(&mut desk, 1);
    assert_eq!(told(&mut desk), [json!(["clean_voice"]), json!([])]);

    voices.answer(VoiceAnswer::Failed(EngineError::Neural(
        "нет памяти".into(),
    )));
    desk.window().wait_until("неудачи", |window| {
        window.app().engine_ports.voices().failures() == 1
    });
    let [awaits, failed] = told(&mut desk);
    assert_eq!(awaits, json!([]), "второго раза не будет");
    assert_eq!(failed[0]["clip"], json!(clip(voice)));
    assert!(failed[0]["refusal"]["reason"].is_string(), "{failed}");

    // Человек выключил очистку и включил снова — это новая попытка, и теперь она удалась.
    voices.answer(VoiceAnswer::Cleaned);
    cleans(&mut desk, VoiceCare::default());
    desk.window().wait_until("неудачу забыли", |window| {
        window.app().engine_ports.voices().failures() == 0
    });
    cleans(&mut desk, care);
    begins(&mut desk, 2);
    desk.window().wait_until("чистого голоса", |window| {
        !window.app().noisy_voices().is_awaited
    });
    assert_eq!(told(&mut desk), [json!([]), json!([])]);
}
