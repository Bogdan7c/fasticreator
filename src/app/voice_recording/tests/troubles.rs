//! Беды во время записи: сказанное встаёт туда, где его говорили, или остаётся файлом, и человек об этом знает.
use super::*;
use crate::{
    app::{
        asleep::OnDemand,
        window_variants_tests::{neighbour_of, removal},
    },
    editor::EditorAction,
    preferences::VoiceSettings,
    session::services::media::fake::is_thrown_from,
};
use media_engine::recording::{LostSound, TakePart, leave_unfinished};
use protocol::{JobState, MakeVariant, ObjectId, VariantId, window::VoiceRecordingEnd};

fn countdown_of(booth: &mut Booth, seconds: u32) {
    let app = booth.window.app();
    app.change_settings(|own| own.voice.countdown_seconds = seconds);
}

/// Отсчитывают столько, сколько выбрал человек. Ноль — сразу, как включился микрофон, а нелепое число прижато к пределу.
#[test]
fn the_countdown_is_as_long_as_the_person_wants() {
    for (chosen, counted) in [(0, 0.0), (1, 1.0), (7, 7.0), (4000, 10.0)] {
        let mut booth = Booth::new();
        countdown_of(&mut booth, chosen);
        let opened = booth.count_down();
        let whole = counted as u32;
        if whole > 0 {
            assert_eq!(booth.stage(), Some(VoiceStage::Counting(whole)));
        }
        while matches!(booth.stage(), Some(VoiceStage::Counting(_))) {
            booth.window.harness.step();
        }
        assert!(matches!(booth.stage(), Some(VoiceStage::Recording(_))));
        assert_eq!(booth.now() - opened, counted, "{chosen}");
    }
}

/// Ползунок в настройках меняет и файл, и следующую запись. Запас и срок подтверждения уходят к записи оттуда же.
#[test]
fn the_settings_of_the_recording_reach_the_recorder() {
    let mut booth = Booth::new();
    let app = booth.window.app();
    app.change_settings(|own| {
        own.voice = VoiceSettings {
            countdown_seconds: 3,
            stock_seconds: 45,
            confirm_seconds: 0,
            ..VoiceSettings::default()
        };
    });
    booth.key(Key::R);
    let order = booth.microphone.state().order.clone().unwrap();
    assert_eq!(order.rules.stock, Duration::from_secs(45));
    assert_eq!(order.rules.confirm_every, Duration::from_secs(1));
    let home = booth._folder.path();
    assert_eq!(order.folders.usual, home.join("Voice recordings"));
    let rescued = home.join("Rescued voice recordings");
    assert_eq!(order.folders.rescued, Some(rescued));
}

/// Микрофон отключился, пока рука тянет ползунок. «Идёт запись» гаснет сразу и у человека, и у программ; ждёт руку только сам дубль.
#[test]
fn a_lost_microphone_is_shown_at_once_even_under_the_hand() {
    let mut booth = Booth::new();
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    assert!(booth.window.app().state.microphone.is_lit());
    // Рука держит мышь в стороне от всего: жест живёт, пока кнопка нажата.
    let aside = egui::Pos2::new(2.0, 2.0);
    booth.window.harness.hover_at(aside);
    booth.window.harness.drag_at(aside);
    booth.window.harness.step();
    let app = booth.window.app();
    app.apply_actions(vec![EditorAction::BeginGesture]);
    let mut take = booth.take(opened, started - opened + 1.0);
    take.interrupted = Some(EngineError::Microphone("unplugged".to_owned()));
    booth.microphone.state().phase = RecordingPhase::Finished(take);
    booth.window.settle();
    assert_eq!(booth.stage(), Some(VoiceStage::Saving));
    assert!(!booth.window.app().state.microphone.is_lit());
    assert!(!booth.window.app().state.player.is_playing());
    assert!(
        booth.voices().is_empty(),
        "посреди жеста документ не меняется"
    );
    booth.window.harness.drop_at(aside);
    booth.window.settle();
    assert_eq!((booth.stage(), booth.voices().len()), (None, 1));
}

/// Диск не отвечает, а человек уходит в другую ветку. Окно не ждёт вечно, индикатор гаснет, только когда микрофон закрыт, а дубль встаёт потом — туда, где его говорили.
#[test]
fn a_take_the_disk_holds_lands_later_where_it_was_said() {
    let mut booth = Booth::new();
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.microphone.state().holds_on = true;
    let app = booth.window.app();
    let other = app.controller.make_variant("Other").unwrap();
    app.show_variant(other);
    booth.window.settle();
    assert_eq!(booth.stage(), None);
    assert_eq!(booth.notice(), notices::RECORDING_STILL_SAVED);
    assert!(booth.window.app().state.microphone.is_lit());
    // Вторую рядом с ним не начинают.
    booth.key(Key::R);
    assert_eq!(booth.stage(), None);
    assert_eq!(booth.notice(), notices::MICROPHONE_STILL_CLOSES);
    booth.microphone.state().holds_on = false;
    booth.window.harness.step();
    assert!(!booth.window.app().state.microphone.is_lit());

    let take = booth.take(opened, started - opened + 1.0);
    booth.microphone.state().phase = RecordingPhase::Finished(take);
    booth.window.wait_until("дубль встал", |window| {
        window.app().leaving_voices.is_empty()
    });
    assert!(booth.voices().is_empty(), "в чужую ветку дубль не встаёт");
    let app = booth.window.app();
    assert_eq!(app.controller.variant(), other);
    app.show_variant(VariantId::MAIN);
    booth.window.settle();
    assert_eq!(booth.voices().len(), 1);
}

/// Первый дубль диск дописал последним, а на том же месте успели сказать второй. Звучит второй: сказан он позже, что бы ни делал диск.
#[test]
fn a_take_that_lands_late_does_not_silence_the_newer_one() {
    let mut booth = Booth::new();
    booth.window.seek(1.0);
    let (opened, started) = booth.roll();
    booth.speak(3.0, 0.5);
    let late = booth.take(opened, started - opened + 3.0);
    let app = booth.window.app();
    let other = app.controller.make_variant("Other").unwrap();
    app.show_variant(other);
    booth.window.settle();
    assert_eq!(booth.notice(), notices::RECORDING_STILL_SAVED);
    booth.window.app().show_variant(VariantId::MAIN);
    booth.window.settle();
    booth.record(2.0, 1.0);
    assert_eq!(booth.pieces(true), [part("Voice 2", 2.0, 3.0)]);
    booth
        .microphone
        .state()
        .former
        .insert(1, RecordingPhase::Finished(late));
    booth.window.wait_until("дубль встал", |window| {
        window.app().leaving_voices.is_empty()
    });
    let mut heard = booth.pieces(true);
    heard.sort_by_key(|(_, from, _)| *from);
    let expected = [
        part("Voice 1", 1.0, 2.0),
        part("Voice 2", 2.0, 3.0),
        part("Voice 1", 3.0, 4.0),
    ];
    assert_eq!(heard, expected);
    assert_eq!(booth.pieces(false), [part("Voice 1", 2.0, 3.0)]);
    let notice = booth.notice();
    assert!(notice.contains("newer take"), "{notice}");
}

/// Отсчёт прервали, или микрофон ещё только включался, а устройство не отпускает. Слушать оно не перестало, и окно говорит об этом до конца: индикатор горит, вторую запись рядом не
/// начать. Отпустило — всё как обычно.
#[test]
fn a_cancelled_recording_is_seen_until_the_device_lets_go() {
    for is_counting in [true, false] {
        let mut booth = Booth::new();
        if is_counting {
            booth.count_down();
        } else {
            booth.key(Key::R);
        }
        booth.microphone.state().holds_on = true;
        booth.key(Key::Escape);
        assert_eq!(booth.stage(), None);
        assert_eq!(booth.notice(), notices::RECORDING_CANCELLED);
        booth.window.harness.step();
        assert!(booth.window.app().state.microphone.is_lit());
        booth.key(Key::R);
        assert_eq!(booth.stage(), None, "вторая запись рядом с первой");
        assert_eq!(booth.notice(), notices::MICROPHONE_STILL_CLOSES);
        assert!(!booth.file().exists(), "файл отменённой остался");
        booth.microphone.state().holds_on = false;
        booth.window.harness.step();
        assert!(!booth.window.app().state.microphone.is_lit());
        assert!(booth.window.app().leaving_voices.is_empty());
        booth.record(0.0, 1.0);
        assert_eq!(booth.voices().len(), 1);
    }
}

/// Дубля не вышло, а сказанное лежит на диске. «Ничего не сохранено» человеку не говорят: называют папку и тут же предлагают вернуть. Ответил «потом» — до следующего запуска не
/// переспрашивают.
#[test]
fn what_was_said_is_offered_when_the_take_fails() {
    let mut booth = Booth::new();
    booth.roll();
    booth.speak(1.0, 0.5);
    let folder = booth._folder.path().join("Voice recordings");
    let left = leave_unfinished(&folder, 65);
    let error = EngineError::Output {
        path: folder.clone(),
        reason: "no room".to_owned(),
    };
    let mut state = booth.microphone.state();
    state.left = vec![left.clone()];
    state.phase = RecordingPhase::Failed(error);
    drop(state);
    booth.window.harness.step();
    let notice = booth.notice();
    assert!(
        notice.contains("is kept in") && notice.contains("Voice recordings"),
        "{notice}"
    );
    let is_asked = |window: &mut Window| window.app().unfinished_voices.is_asked();
    booth.window.wait_until("вопроса", is_asked);
    booth.window.settle();
    booth.window.click("Later");
    booth.window.settle();
    let app = booth.window.app();
    assert!(!app.unfinished_voices.is_asked() && left.exists());
    app.offer_what_is_left(&[left]);
    for _ in 0..20 {
        booth.window.settle();
        assert!(!booth.window.app().unfinished_voices.is_asked());
    }
}

/// Ненужную запись убирают, но не сразу: сперва переспрашивают, и «нет» возвращает к прежнему вопросу. Уходит она в корзину, а не насовсем.
#[test]
fn an_unwanted_recording_goes_to_the_trash_after_a_second_question() {
    let mut booth = Booth::new();
    let home = TempDir::new("voice-unwanted");
    let path = leave_unfinished(&home.path().join("Voice recordings"), 65);
    booth.window.app().data_folder = Some(home.path().to_owned());
    booth.window.wait_until("вопроса", |window| {
        window.app().unfinished_voices.is_asked()
    });
    for answer in ["Keep", "Move to trash"] {
        booth.window.settle();
        booth.window.click(notices::DISCARD_VOICES);
        booth.window.settle();
        assert!(path.exists(), "убрали без второго вопроса");
        booth.window.harness.get_by_label_contains("from the trash");
        booth.window.click(answer);
    }
    booth
        .window
        .wait_until("корзины", |_| is_thrown_from(path.parent().unwrap()));
    assert!(!path.exists());
    booth.window.wait_until("ответа", |window| {
        window.app().state.last_notice.as_deref() == Some(notices::VOICE_IN_TRASH)
    });
    assert!(!booth.window.app().unfinished_voices.is_asked());
}

/// Диск замков не умеет, и по свежему файлу не понять, пишут ли его: скажет только время. Окно ждёт его само и ищет ещё раз, а не откладывает до следующего запуска.
#[test]
fn a_recording_that_could_be_alive_is_looked_for_again() {
    let mut booth = Booth::new();
    let folder = booth._folder.path().join("Voice recordings");
    booth.window.wait_until("первого поиска", |window| {
        window.app().asked_works.is_empty()
    });
    leave_unfinished(&folder, 65);
    for _ in 0..20 {
        booth.window.settle();
        assert!(!booth.window.app().unfinished_voices.is_asked());
    }
    let told = serde_json::json!({ "found": [], "look_again_in": 0.2 });
    let state = JobState::Done { result: Some(told) };
    booth
        .window
        .app()
        .end_voice_search(crate::app::asked_works::Ending {
            state,
            is_same_project: true,
        });
    booth.window.wait_until("вопроса", |window| {
        window.app().unfinished_voices.is_asked()
    });
}

/// Пока человек отвечал, под тем же именем легла другая запись. Её он не видел, и в корзину она не уходит: о ней спрашивают заново.
#[test]
fn a_recording_that_was_never_shown_is_not_removed() {
    let mut booth = Booth::new();
    let home = TempDir::new("voice-another");
    let folder = home.path().join("Voice recordings");
    let path = leave_unfinished(&folder, 65);
    booth.window.app().data_folder = Some(home.path().to_owned());
    let is_asked = |window: &mut Window| window.app().unfinished_voices.is_asked();
    booth.window.wait_until("вопроса", is_asked);
    booth.window.settle();
    booth.window.click(notices::DISCARD_VOICES);
    booth.window.settle();
    std::fs::remove_file(&path).unwrap();
    leave_unfinished(&folder, 7);
    booth.window.click("Move to trash");
    booth.window.wait_until("нового вопроса", is_asked);
    booth.window.settle();
    assert!(path.exists() && !is_thrown_from(path.parent().unwrap()));
    booth.window.harness.get_by_label_contains("0:07");
    // А эту он видел.
    booth.window.click(notices::DISCARD_VOICES);
    booth.window.settle();
    booth.window.click("Move to trash");
    booth
        .window
        .wait_until("корзины", |_| is_thrown_from(path.parent().unwrap()));
}

/// Пока человек читал вопрос, нашлась ещё одна. Вопрос под рукой не растёт, ответ относится к прочитанному, а о новой спрашивают следом.
#[test]
fn a_question_does_not_grow_under_the_hand() {
    let mut booth = Booth::new();
    let home = TempDir::new("voice-next");
    let folder = home.path().join("Voice recordings");
    let first = leave_unfinished(&folder, 65);
    booth.window.app().data_folder = Some(home.path().to_owned());
    let is_asked = |window: &mut Window| window.app().unfinished_voices.is_asked();
    booth.window.wait_until("вопроса", is_asked);
    let second = folder.join("Voice 2 (unfinished).wav");
    std::fs::rename(leave_unfinished(&folder.join("other"), 7), &second).unwrap();
    booth
        .window
        .app()
        .offer_what_is_left(std::slice::from_ref(&second));
    booth.window.settle();
    booth.window.wait_until("нового поиска", |window| {
        window.app().asked_works.is_empty()
    });
    booth.window.settle();
    let reads = |booth: &Booth, words: &str| {
        let harness = &booth.window.harness;
        harness.query_all_by_label_contains(words).next().is_some()
    };
    assert!(reads(&booth, "1:05") && !reads(&booth, "0:07"));
    booth.window.click("Later");
    booth.window.settle();
    booth.window.wait_until("вопроса о новой", is_asked);
    booth.window.settle();
    assert!(!reads(&booth, "1:05") && reads(&booth, "0:07"));
    assert!(first.exists() && second.exists());
}

/// То же при возвращении: в проект не попадает голос, которого человек не видел, а сам чужой файл остаётся нетронутым.
#[test]
fn a_recording_that_was_never_shown_is_not_restored() {
    let mut booth = Booth::new();
    let home = TempDir::new("voice-another-restored");
    let folder = home.path().join("Voice recordings");
    let path = leave_unfinished(&folder, 65);
    booth.window.app().data_folder = Some(home.path().to_owned());
    let is_asked = |window: &mut Window| window.app().unfinished_voices.is_asked();
    booth.window.wait_until("вопроса", is_asked);
    booth.window.settle();
    std::fs::remove_file(&path).unwrap();
    leave_unfinished(&folder, 7);
    let untouched = std::fs::read(&path).unwrap();
    booth.window.click("Restore");
    booth.window.wait_until("нового вопроса", is_asked);
    booth.window.settle();
    assert_eq!(std::fs::read(&path).unwrap(), untouched);
    booth.window.harness.get_by_label_contains("0:07");
    // А эту он видел.
    booth.window.click("Restore");
    let restored = folder.join("Voice 1.wav");
    booth
        .window
        .wait_until("возвращения", |_| restored.exists());
}

/// Человек закрывает проект, а диск молчит. Окно ждёт не дольше, чем ему осталось, а дубль, который дописался уже при другом проекте, остаётся файлом.
#[test]
fn a_take_of_a_closed_project_is_kept_aside() {
    let mut booth = Booth::new();
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    let app = booth.window.app();
    app.last_work.ends_within(Duration::ZERO);
    app.keep_voice_take_now();
    assert_eq!(app.leaving_voices.len(), 1);
    let empty = crate::model::project::Project::new(Default::default());
    app.controller
        .host()
        .open(kernel::Opened::new(empty))
        .unwrap();
    booth.window.settle();
    let take = booth.take(opened, started - opened + 1.0);
    booth.microphone.state().phase = RecordingPhase::Finished(take);
    booth.window.settle();
    assert!(booth.window.app().leaving_voices.is_empty() && booth.voices().is_empty());
    let notice = booth.notice();
    assert!(
        notice.starts_with(notices::VOICE_PROJECT_CLOSED),
        "{notice}"
    );
    assert!(booth.file().exists());
}

/// Ветку, в которой говорили, убрал кто-то другой, и окно оказалось в той, откуда она выросла. Дубль остаётся файлом: чужого он не глушит.
#[test]
fn a_take_of_a_removed_branch_is_kept_aside() {
    let mut booth = Booth::new();
    booth.record(1.0, 2.0);
    let app = booth.window.app();
    let (session, link) = neighbour_of(app);
    let wanted = MakeVariant {
        name: "Helper's".to_owned(),
        parent: VariantId::MAIN,
        at: None,
    };
    let made = session.make_variant(link, &wanted).unwrap().id;
    booth.window.settle();
    booth.window.app().show_variant(made);
    booth.window.settle();
    booth.window.seek(1.0);
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    session
        .remove_variant(link, removal(&session, link, made))
        .unwrap();
    booth.window.settle();
    assert_eq!(booth.window.app().controller.variant(), VariantId::MAIN);
    let before = booth.window.app().document().clone();
    let take = booth.take(opened, started - opened + 1.0);
    booth.microphone.state().phase = RecordingPhase::Finished(take);
    booth.window.settle();
    assert_eq!(booth.stage(), None);
    assert!(
        *booth.window.app().document() == before,
        "дубль встал в чужую ветку"
    );
    assert!(booth.file().exists());
    let notice = booth.notice();
    assert!(notice.starts_with(notices::VOICE_PLACE_GONE), "{notice}");
    assert!(
        notice.contains("Voice 2") && notice.contains("Voice recordings"),
        "{notice}"
    );
}

/// Новый дубль лёг поверх середины прежнего и разрезал его. Программам называют новый клип, а не обрезок.
#[test]
fn the_clip_that_is_told_is_the_new_one() {
    let mut booth = Booth::new();
    booth.record(1.0, 5.0);
    booth.record(2.0, 1.0);
    let voices = booth.voices();
    assert_eq!(voices.len(), 4);
    let new = voices.iter().find(|clip| clip.name() == "Voice 2").unwrap();
    let new = ObjectId::Clip(new.id().value());
    let told = booth.window.app().voice_end.clone();
    let expected = VoiceRecordingEnd::Placed {
        clip: new,
        interrupted: None,
    };
    assert_eq!(told, Some(expected));
}

/// Диск отказал посреди записи, и дубль лежит в двух файлах с нахлёстом. На монтаже они встают встык на одну дорожку, и отменяются одним шагом.
#[test]
fn a_take_in_two_files_stands_as_one() {
    let mut booth = Booth::new();
    let before = booth.window.app().document().clone();
    let (opened, started) = booth.roll();
    booth.speak(4.0, 0.5);
    let length = started - opened + 4.0;
    let mut take = booth.take(opened, length);
    let second = booth.file().with_file_name("Voice 2.wav");
    std::fs::write(&second, b"").unwrap();
    let time = MediaTime::from_secs_f64;
    // Первый файл обрывается на пятой секунде, второй начат секундой раньше.
    take.parts[0].length = time(5.01);
    take.parts.push(TakePart {
        start: time(4.01),
        is_rescued: true,
        ..TakePart::whole(second, time(length - 4.01))
    });
    take.lost.by_disk = time(0.25);
    booth.microphone.state().on_finish = Some(RecordingPhase::Finished(take));
    booth.key(Key::R);
    let voices = booth.voices();
    let spans: Vec<_> = voices
        .iter()
        .map(|clip| (clip.start(), clip.end()))
        .collect();
    let [(from, joint), (next, to)] = spans[..] else {
        panic!("{spans:?}");
    };
    assert_eq!((from, joint, to), (seconds(0.0), next, seconds(4.0)));
    let document = booth.window.app().document().clone();
    let on_track = |name: &str| {
        let mut tracks = document.tracks().iter();
        let holds =
            |own: &crate::model::project::Track| own.clips().iter().any(|clip| clip.name() == name);
        tracks.position(holds)
    };
    assert_eq!(on_track("Voice 1"), on_track("Voice 2"));
    let notice = booth.notice();
    for part in [
        "Voice 1 and Voice 2",
        "0.25 s of sound is lost",
        "The usual folder failed",
    ] {
        assert!(notice.contains(part), "{notice}");
    }
    booth.window.press(Modifiers::CTRL, Key::Z);
    assert!(
        *booth.window.app().document() == before,
        "шагов было больше одного"
    );
}

/// О пропаже говорят, пока ещё можно повторить фразу.
#[test]
fn lost_sound_is_shown_while_the_person_is_still_speaking() {
    let mut booth = Booth::new();
    booth.roll();
    booth.speak(1.0, 0.5);
    booth.microphone.state().lost = LostSound {
        by_disk: MediaTime::from_secs_f64(1.5),
        by_card: MediaTime::ZERO,
    };
    booth.window.harness.step();
    assert!(matches!(booth.stage(), Some(VoiceStage::Recording(_))));
    let app = booth.window.app();
    let lost = app.state.voice.as_ref().unwrap().lost;
    assert_eq!(lost.whole(), MediaTime::from_secs_f64(1.5));
}

/// Компьютер гасят на отсчёте. Человек записи не отменял, а начать говорить мог и раньше нуля: файл остаётся.
#[test]
fn the_system_ending_the_window_does_not_throw_the_countdown_away() {
    let mut booth = Booth::new();
    let opened = booth.count_down();
    booth.will_give(opened, 1.0);
    let places = SafePlaces::within(booth._folder.path());
    let app = booth.window.app();
    app.keep_copies_in(places);
    assert_eq!(app.end_by_system(), Farewell::Done);
    assert!(app.voice.is_none());
    assert!(booth.file().exists());
}

/// Прошлый раз программа упала посреди записи. При запуске её находят, спрашивают один раз, и возвращённая ложится в библиотеку целой.
#[test]
fn a_recording_that_was_cut_off_is_offered_and_restored() {
    for restores in [true, false] {
        let mut booth = Booth::new();
        let folder = booth._folder.path().join("Voice recordings");
        // Папку сменили: искать в новой будут заново, как после открытия другого проекта.
        let elsewhere = TempDir::new("voice-elsewhere");
        let home = if restores {
            booth._folder.path()
        } else {
            elsewhere.path()
        };
        let folder = if restores {
            folder
        } else {
            home.join("Voice recordings")
        };
        let path = leave_unfinished(&folder, 65);
        booth.window.app().data_folder = Some(home.to_owned());
        booth.window.wait_until("вопроса", |window| {
            window.app().unfinished_voices.is_asked()
        });
        // Свежий вопрос первые кадры ещё встаёт на своё место, и щелчок пришёлся бы мимо кнопки.
        booth.window.settle();
        booth.window.harness.get_by_label_contains("1:05");
        booth
            .window
            .click(if restores { "Restore" } else { "Later" });
        booth.window.settle();
        assert!(!booth.window.app().unfinished_voices.is_asked());
        if !restores {
            assert!(path.exists());
            continue;
        }
        let restored = folder.join("Voice 1.wav");
        booth
            .window
            .wait_until("возвращения", |_| restored.exists());
        assert!(!path.exists());
        booth.window.wait_until("ввоза", |window| {
            let mut sources = window.app().document().media_sources().iter();
            sources.any(|own| own.name().starts_with("Voice 1"))
        });
    }
}

/// Дубль дописали, когда окно давно уснуло. По часам оно на диск не смотрит: о готовом файле говорит сама запись.
#[test]
fn a_take_saved_at_last_wakes_the_window() {
    let mut booth = Booth::new();
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.microphone.state().holds_on = true;
    let take = booth.take(opened, started - opened + 1.0);
    let app = booth.window.app();
    app.last_work.ends_within(Duration::ZERO);
    app.keep_voice_take_now();
    assert_eq!(app.leaving_voices.len(), 1);

    let (context, lived) = (booth.window.harness.ctx.clone(), booth.now());
    let mut frames = OnDemand::of(&context, booth.window.app(), lived);
    frames.rest(booth.window.app());
    booth.microphone.state().holds_on = false;
    booth.microphone.state().phase = RecordingPhase::Finished(take);
    // Так о готовом файле говорит настоящая запись.
    context.request_repaint();
    while !booth.window.app().leaving_voices.is_empty() {
        frames.next(booth.window.app(), "дубля, который дописан");
    }
    assert_eq!(booth.voices().len(), 1);
    frames.rest(booth.window.app());
}
