//! Чтение не будит окна, а новости о нём не чаще, чем просил человек.
use super::*;
use crate::{
    model::{
        mask::{MaskOwner, MaskTemplate},
        project::MaskEdit,
        time::Time,
    },
    session::{
        ClientSettings,
        door::{Access, Level},
    },
    ui::connections::words,
};
use client::News;
use kernel::reasons;
use protocol::{CapabilityKind, ClientId, EventBody, Topic, window::WindowPart};

/// Что рассказали об окне к этому мигу.
fn heard(client: &Client) -> Vec<(Option<ClientId>, Vec<WindowPart>, String, bool)> {
    let mut heard = Vec::new();
    // Новости идут через настоящий канал: последняя уже в пути, и её немного ждут.
    while let Some(news) = client.next_news(Duration::from_millis(200)).unwrap() {
        if let News::Event(event) = news
            && let EventBody::WindowChanged {
                changed,
                at,
                is_playing,
                ..
            } = &event.body
        {
            heard.push((event.client, changed.clone(), at.clone(), *is_playing));
        }
    }
    heard
}

/// Окно стоит, кадров нет, а место показа программа читает нынешнее. И самого окна чтение не будит.
#[test]
fn reading_needs_no_frame_of_the_window() {
    let mut desk = Desk::new();
    desk.done("player.play", json!({ "from": "1s" }));
    // Часы проигрывателя проверок ведёт кадр. Здесь нужно, чтобы нынешний кадр пришёлся на настоящее сейчас.
    let time = desk.window().harness.ctx.input(|input| input.time);
    let epoch = Instant::now().checked_sub(Duration::from_secs_f64(time));
    desk.app().fake_playback().state().epoch = epoch.unwrap();
    // Место измеряют заново не каждый кадр, а через заданный промежуток.
    desk.window().settle();
    let frames = desk.window().harness.ctx.cumulative_frame_nr();
    let place = |state: WindowState| {
        let at = state.player.at.trim_end_matches('s').parse::<f64>();
        at.unwrap_or_else(|_| panic!("{}", state.player.at))
    };
    let first = place(desk.state());
    std::thread::sleep(Duration::from_millis(1200));
    let state = desk.state();
    let version = state.version;
    assert!(state.player.is_playing);
    let second = place(state);
    assert!(second > first, "плейхед стоит: {first} {second}");
    assert_eq!(desk.state().version, version);
    assert_eq!(
        desk.window().harness.ctx.cumulative_frame_nr(),
        frames,
        "чтение нарисовало кадр"
    );
}

/// Сделанное программой рассказано всем с её именем, сделанное человеком — с именем окна. В покое новостей нет.
#[test]
fn a_change_is_told_with_its_author() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.client.subscribe(&[Topic::Playback]).unwrap();
    desk.done("player.seek", json!({ "at": "3s" }));
    let told = heard(&desk.client);
    let own = desk.client.id();
    let moved = told.iter().find(|(by, ..)| *by == Some(own)).unwrap();
    assert_eq!(
        (&moved.1[..], moved.2.as_str()),
        (&[WindowPart::Player][..], "3s")
    );

    desk.app().state.select_clip(first);
    for _ in 0..20 {
        desk.window().harness.step();
    }
    let told = heard(&desk.client);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].1, [WindowPart::Chosen]);
    assert_ne!(told[0].0, Some(own), "человека приняли за программу");
    for _ in 0..100 {
        desk.window().harness.step();
    }
    assert_eq!(heard(&desk.client), [], "в покое рассказывать нечего");
}

/// Программа сдвинула плейхед, и тут же его сдвинул человек. Срок новостей не вышел, но сложить их в одну нельзя: автор у каждой
/// свой, и сказано в ней о том, что сделал он, а не о том, что стало потом.
#[test]
fn news_of_two_authors_are_never_one() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    let settings = ClientSettings {
        window_milliseconds: 60_000,
        ..ClientSettings::default()
    };
    desk.app().workspace.pretend_clients(settings);
    desk.client.subscribe(&[Topic::Playback]).unwrap();
    // Первая новость уходит сразу, а дальше срок уже идёт.
    desk.app().state.select_clip(first);
    desk.window().settle();
    heard(&desk.client);
    desk.done("player.seek", json!({ "at": "3s" }));
    assert_eq!(heard(&desk.client), [], "срок ещё не вышел");
    desk.window().seek(5.0);
    let told = heard(&desk.client);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, Some(desk.client.id()));
    assert_eq!(
        (&told[0].1[..], told[0].2.as_str()),
        (&[WindowPart::Player][..], "3s")
    );
}

/// Маску открыл человек, а стёрла её программа. Панель закроет инструмент, когда до неё дойдёт очередь, но в снимке маски уже нет.
#[test]
fn what_is_gone_is_not_told() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.app().state.select_clip(first);
    desk.run(EditorCommand::EditClipMask {
        clip: first,
        edit: MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::whole_picture(0.5),
        },
    });
    let mask = desk.state().open.mask.expect("маска не открыта");
    let place = protocol::Place::root(protocol::VariantId::MAIN);
    let now = desk.client.situation().unwrap().revision;
    let edit = desk.client.edit(place, now);
    edit.command("mask.remove", json!({ "clip": clip(first), "mask": mask }))
        .send()
        .unwrap();
    // Ни одна панель ещё не рисовалась.
    let context = desk.window().harness.ctx.clone();
    desk.app().follow_others();
    desk.app().follow_door(&context);
    assert_eq!(desk.state().open.mask, None);
}

/// Пока показ идёт, о его ходе рассказывают через заданный промежуток, а частые перемены складываются.
#[test]
fn the_rate_of_news_is_what_the_person_set() {
    let mut desk = Desk::new();
    let settings = ClientSettings {
        window_milliseconds: 1_000,
        playhead_milliseconds: 1_000,
        ..ClientSettings::default()
    };
    desk.app().workspace.pretend_clients(settings);
    desk.window().settle();
    desk.client.subscribe(&[Topic::Playback]).unwrap();
    desk.done("player.play", json!({ "from": "0s" }));
    let begun = desk.app().state.player.playhead();
    let is_early = |at: Time| at < seconds(4.5);
    let version = desk.state().version;
    let mut frames = 0;
    while is_early(desk.app().state.player.playhead()) {
        desk.window().harness.step();
        frames += 1;
    }
    assert_eq!(desk.state().version, version, "ход показа — не перемена");
    let told = heard(&desk.client);
    let walked = desk.app().state.player.playhead().as_secs_f64() - begun.as_secs_f64();
    let most = walked.ceil() as usize + 2;
    assert!(told.len() >= 3, "{told:?}");
    assert!(told.len() <= most, "{} за {walked} с: {told:?}", told.len());
    assert!(frames > told.len(), "проверять нечего: {frames} кадров");
    assert!(told.iter().all(|(_, _, _, is_playing)| *is_playing));

    // Десять перемен подряд — одна или две новости, и последняя говорит правду.
    desk.done("player.pause", json!({}));
    for _ in 0..30 {
        desk.window().harness.step();
    }
    heard(&desk.client);
    for step in 0..10 {
        let at = seconds(f64::from(step) / 10.0);
        desk.app()
            .apply_transport_action(crate::state::player::TransportAction::Seek(at));
        desk.window().harness.step();
    }
    for _ in 0..30 {
        desk.window().harness.step();
    }
    let told = heard(&desk.client);
    assert!(told.len() <= 5, "{told:?}");
    assert_eq!(told.last().unwrap().2, "0.9s");
    assert_eq!(desk.state().player.at, "0.9s");
}

/// Без права смотреть проект окна не видно, без права управлять показом о нём не просят, и ни одной новости такой программе нет.
#[test]
fn rights_are_checked_by_the_kernel() {
    let mut desk = Desk::new();
    let watcher = desk.bench.guest("Watcher", vec![grant(Right::ReadProject)]);
    assert_eq!(watcher.window().unwrap().chosen, Default::default());
    for (action, input) in [
        ("window.show", json!({})),
        ("window.point_at", json!({ "at": "nothing" })),
        ("player.play", json!({})),
        ("player.pause", json!({})),
        ("player.seek", json!({ "at": "1s" })),
        ("player.listen_without_gaps", json!({})),
    ] {
        let refused = desk.bench.act(&watcher, action, input).unwrap_err();
        let refusal = refused.refusal().unwrap();
        assert_eq!(refusal.missing_right, Some(Right::ControlPlayback));
    }
    let blind = desk
        .bench
        .guest("Blind", vec![grant(Right::ControlPlayback)]);
    let refusal = blind.window().unwrap_err();
    let missing = refusal.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::ReadProject));
    blind.subscribe(&[Topic::Playback]).unwrap();
    desk.done("player.play", json!({}));
    desk.done("player.pause", json!({}));
    assert_eq!(heard(&blind), []);
}

/// Просьба ждала окна, а человек тем временем открыл другой проект: она не о нём, хотя клип с таким номером есть и там.
#[test]
fn a_wish_about_the_former_project_is_not_done_in_the_new_one() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    let refused = desk.queued(
        |client| client.point_at(PointTarget::Object(clip(first)), None),
        |desk| {
            let twin = desk.app().document().clone();
            let origin = crate::editor::DocumentOrigin::New;
            desk.app().replace_document(twin, origin);
        },
    );
    let refusal = refused.unwrap_err();
    assert_eq!(refusal.reason(), Some(reasons::PROJECT_REPLACED));
    assert!(desk.app().state.pointing.is_empty());
}

/// На странице подключений говорят словами, что программа сделала последним, а не именем из языка сообщений. Новое действие без
/// слов сюда не проходит.
#[test]
fn every_action_has_words_for_the_person() {
    let mut desk = Desk::new();
    let session = desk.app().controller.host().session();
    let capabilities = session.capabilities();
    let actions = capabilities.0.iter();
    let actions =
        actions.filter(|own| matches!(own.kind, CapabilityKind::Action | CapabilityKind::Job));
    let ids: Vec<_> = actions.map(|own| own.id.as_str()).collect();
    assert!(ids.contains(&"player.play") && ids.contains(&"export.video"));
    for id in ids {
        assert!(words::acted(id).is_some(), "нет слов для {id}");
    }
}

/// Право на окно спрашивают словами: человек понимает, на что соглашается.
#[test]
fn the_person_is_asked_about_the_window_in_words() {
    let mut desk = Desk::new();
    let ask = Grant {
        decision: Decision::Ask,
        ..grant(Right::ControlPlayback)
    };
    let guest = desk
        .bench
        .guest("Pilot", vec![grant(Right::ReadProject), ask]);
    let card = "Pilot wants to control the window and playback";
    let (bench, play) = (&mut desk.bench, || guest.act("player.play", json!({})));
    bench.answers(card, "Allow once", play).unwrap();
    assert!(desk.app().state.player.is_playing());
    let (bench, pause) = (&mut desk.bench, || guest.act("player.pause", json!({})));
    let refused = bench.answers(card, "Don’t allow", pause).unwrap_err();
    let code = refused.refusal().unwrap().code;
    assert_eq!(code, protocol::RefusalCode::Forbidden);
    assert!(
        desk.app().state.player.is_playing(),
        "остановили без согласия"
    );
}

/// Разговор с окном из описания для чужих программ повторяется слово в слово.
#[cfg(unix)]
#[test]
fn the_conversation_of_the_guide_is_true() {
    use super::dialogs::{dialogs, repeat};
    let mut bench = Bench::around(Window::new());
    let access = Access::usual(Level::Edit);
    let (connector, secret) = bench.connector("My helper", access.grants());
    let address = std::path::PathBuf::from(bench.address());
    let written = dialogs("dialog with a window");
    assert_eq!(written.len(), 1);
    bench.while_it_lives(|| repeat(written, &address, (&connector, &secret)));
}
