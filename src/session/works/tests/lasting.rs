//! Просьбы, которые остаются в силе: вход поменяли посреди работы, и её делают заново, хотя за ней никто не смотрит.
use super::{
    early::{Customer, DRAW, until},
    track_again::led,
    *,
};
use crate::{
    model::{
        ids::ClipId,
        media::MediaKind,
        project::{ClipSpec, MediaPlace, NewTrackPlace, Speed, TrackingEdit},
        sound_care::{RoleChoice, SoundRole},
        time::TimeRange,
    },
    session::services::objects::search::SEARCH,
};
use protocol::VariantId;

/// Столько монтаж стоит нетронутым, прежде чем просят снова.
const CALM: Duration = Duration::from_millis(250);
/// За это время повтор обязан был бы начаться.
const LONG_ENOUGH: Duration = Duration::from_millis(700);
/// Названный срок повтора — три секунды. Столько ждут с запасом на занятую машину.
const WELL_PAST_PATIENCE: Duration = Duration::from_secs(30);

const IN_MAIN: Pursuit = Pursuit {
    variant: VariantId::MAIN,
    former: Former::Unnamed,
};

impl Customer<'_> {
    fn stands_on(&self, action: &str, input: Value) -> Ticket {
        let action = self.action(action, "pursued", input);
        self.clerk.pursue(action, IN_MAIN)
    }

    /// Ждёт конца и следит, чтобы по дороге просьба ни разу не назвалась устаревшей.
    fn end_without_a_slip(&self, ticket: &Ticket) -> JobState {
        until("конца", || {
            let state = self.state(ticket);
            assert_ne!(state, JobState::Outdated, "проговорилась");
            state.is_over()
        });
        self.state(ticket)
    }
}

/// Номер работы, которая стоит за билетом: служба берётся за дело раньше, чем он его узнаёт.
fn placed_job(ticket: &Ticket) -> JobId {
    until("номера работы", || ticket.job().is_some());
    ticket.job().unwrap()
}

fn louder(bench: &Bench, db: f64) {
    bench.person(EditorCommand::SetTrackState {
        track: bench.track,
        state: TrackState::Volume(Volume::from_db(db)),
    });
}

/// Двигает ровность голоса. Ответ — клип, на котором он звучит.
fn evens(bench: &Bench, percent: f32) -> ClipId {
    let document = bench.document();
    let voice = &document.track(bench.track).unwrap().clips()[0];
    let care = voice.voice_care().with_evenness(percent);
    let clip = voice.id();
    bench.person(EditorCommand::SetClipVoiceCare { clip, care });
    clip
}

/// Правит сам монтаж: на новой дорожке звучит ещё один клип. Общая громкость от этого другая, а ползунков никто не трогал.
fn adds_a_clip(bench: &Bench) {
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(12.0).unwrap()).unwrap();
    let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
    let spec = ClipSpec::media_stream("more", bench.media, stream, range, Time::ZERO, speed);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    bench.person(EditorCommand::InsertMedia { spec, place });
}

/// Громкость дорожки поменяли, пока служба работала. Дело делают заново, билет всё это время один, и кончается он удачей. Обычная просьба, как и просьба чужой программы, кончилась бы
/// `outdated`.
#[test]
fn the_same_is_asked_again_about_the_present_montage() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let pursued = customer.stands_on(DRAW, json!({}));
    bench.draws.wait_for_work();
    let first = placed_job(&pursued);
    louder(&bench, -3.0);
    bench.draws.open();
    until("конца первой", || {
        bench.job(first).state.is_over()
    });
    assert_eq!(bench.job(first).state, JobState::Outdated);
    let end = customer.end_without_a_slip(&pursued);
    assert!(matches!(end, JobState::Done { .. }), "{end:?}");
    assert_ne!(pursued.job(), Some(first));
    assert_eq!(bench.drawn.load(Ordering::SeqCst), 2);
    until("ухода", || !customer.clerk.waiting_threads().1);
}

/// Итог — о нынешнем монтаже: звук выровняли так, как выровняли бы, попроси об этом сейчас. И правка одна, а не по одной на попытку.
#[test]
fn what_comes_out_is_about_the_montage_of_now() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    // Посчитанное ждёт, пока разрешат править: монтаж поменяется раньше, чем оно ляжет.
    bench.host.refuse_edits(NoEdits::Ending);
    let pursued = customer.stands_on(balance::BALANCE, podcast());
    until("работы", || pursued.is_placed());
    adds_a_clip(&bench);
    bench.host.accept_edits(NoEdits::Ending);
    let before = bench.host.revision().0;
    let end = customer.end_without_a_slip(&pursued);
    assert!(matches!(end, JobState::Done { .. }), "{end:?}");
    assert_eq!(bench.host.revision().0, before + 1);

    let afresh = Bench::new();
    adds_a_clip(&afresh);
    let job = afresh.orders(afresh.owner, balance::BALANCE, podcast());
    afresh.ended(job);
    assert!((bench.master() - afresh.master()).abs() < 1e-9);
    let plain = Bench::new();
    let job = plain.orders(plain.owner, balance::BALANCE, podcast());
    plain.ended(job);
    assert!((bench.master() - plain.master()).abs() > 1.0, "о прежнем");
}

/// Остаться в силе — значит посчитать заново, а не переписать то, что решили позже. Добавили клип — баланс ждут уже для нового монтажа, и громкости новой дорожки никто ещё не решал. А общий выход
/// или дорожку, которые он ставит, поставили рукой — повтора нет, сколько бы их ни было до того, ничего не меняется, и отказ называет, что именно. Вернули на место — это тоже решение.
#[test]
fn what_a_hand_has_set_since_is_never_written_over() {
    let cases = [
        ("output", -7.0),
        ("track", -12.0),
        ("track", 0.0),
        ("clip", 0.0),
    ];
    for (what, value) in cases {
        let bench = Bench::new();
        match what {
            "track" => louder(&bench, -3.0),
            "clip" => drop(evens(&bench, 70.0)),
            _ => {}
        }
        let customer = Customer::of(&bench);
        bench.host.refuse_edits(NoEdits::Ending);
        let pursued = customer.stands_on(balance::BALANCE, podcast());
        until("работы", || pursued.is_placed());
        let first = pursued.job();
        adds_a_clip(&bench);
        until("повтора", || {
            pursued.is_placed() && pursued.job() != first
        });
        let changed = match what {
            "track" => {
                louder(&bench, value);
                format!("track:{}", bench.track.value())
            }
            "clip" => format!("clip:{}", evens(&bench, value as f32).value()),
            _ => {
                let document = bench.document();
                let before = document.project_settings();
                let audio = before.audio().with_master(Volume::from_db(value));
                let edits = before.with_audio(audio).edits_since(before);
                bench.person(EditorCommand::EditProjectSettings { edits });
                what.to_owned()
            }
        };
        let by_hand = bench.document();
        bench.host.accept_edits(NoEdits::Ending);
        let JobState::Failed { refusal } = customer.end_without_a_slip(&pursued) else {
            panic!("{what}, {value}: переписали поставленное рукой");
        };
        assert_eq!(reason(&refusal), "job.target_changed");
        assert_eq!(refusal.details["changed"], json!([changed]));
        assert!(bench.document() == by_hand, "{what}, {value}");
    }
}

/// Баланс ставит не всё, что мог бы. В монтаже одна музыка — громкости дорожки он не тронет: класть её не под что, хватает общего выхода. Ровность, которую уже двигали рукой, он оставляет, была
/// она такой до просьбы или стала после. Поправили это, пока он считал, — ему не помеха: выход он считает уже по новому, а поставленное рукой цело.
#[test]
fn what_the_balance_will_not_set_does_not_stop_it() {
    for (what, before) in [("volume", 0.0), ("evenness", 70.0), ("evenness", 0.0)] {
        let bench = Bench::new();
        if what == "volume" {
            bench.person(EditorCommand::SetTrackState {
                track: bench.track,
                state: TrackState::Role(RoleChoice::Chosen(SoundRole::Music)),
            });
        } else if before > 0.0 {
            evens(&bench, before);
        }
        let customer = Customer::of(&bench);
        bench.host.refuse_edits(NoEdits::Ending);
        let pursued = customer.stands_on(balance::BALANCE, podcast());
        until("работы", || pursued.is_placed());
        if what == "volume" {
            louder(&bench, -12.0);
        } else {
            evens(&bench, 40.0);
        }
        bench.host.accept_edits(NoEdits::Ending);
        let end = customer.end_without_a_slip(&pursued);
        assert!(
            matches!(end, JobState::Done { .. }),
            "{what}, {before}: {end:?}"
        );
        let document = bench.document();
        let track = document.track(bench.track).unwrap();
        if what == "volume" {
            assert_eq!(track.mix().volume, Volume::from_db(-12.0));
        } else {
            let evenness = track.clips()[0].voice_care().evenness();
            assert!((evenness - 40.0).abs() < 1e-3, "{before}: {evenness}");
        }
        // Выход — по нынешнему: попроси об этом сейчас, вышло бы то же.
        let set = bench.master();
        bench.ended(bench.orders(bench.owner, balance::BALANCE, podcast()));
        assert!((bench.master() - set).abs() < 0.2, "{what}, {before}");
    }
}

/// Пока искали предмет, за которым поедет титр, титр привязали рукой к другому. Это сделали позже: титр остаётся при своей привязке, а лишнего предмета в проекте нет. Так же и чужой программе:
/// её работа кончается `outdated`, ничего не тронув.
#[test]
fn a_title_tied_by_hand_meanwhile_keeps_its_tie() {
    for is_program in [false, true] {
        let (street, _) = led();
        let title = street.title;
        let tie = |follow| {
            let clip = title;
            let seen_at = Time::ZERO;
            street
                .bench
                .person(EditorCommand::EditTracking(TrackingEdit::Follow {
                    clip,
                    follow,
                    seen_at,
                }));
        };
        let tied_to = || {
            *street
                .bench
                .document()
                .clip(title)
                .unwrap()
                .follow()
                .unwrap()
        };
        let by_hand = tied_to();
        tie(None);
        let customer = Customer::of(&street.bench);
        street.bench.host.refuse_edits(NoEdits::Ending);
        let pursued = if is_program {
            let job = street.searches(street.leading_title());
            Ticket::of_tests(Some(job))
        } else {
            let pursued = customer.stands_on(SEARCH, street.leading_title());
            until("поиска", || !street.orders().is_empty());
            pursued
        };
        street.finds(240, Some(Ok(())));
        // Найденное ждёт, пока разрешат править.
        until("найденного", || street.orders().is_empty());
        tie(Some(by_hand));
        street.bench.host.accept_edits(NoEdits::Ending);
        match customer.end(&pursued) {
            JobState::Failed { refusal } if !is_program => {
                assert_eq!(reason(&refusal), "job.target_changed");
                assert_eq!(refusal.details["changed"], json!(["follow"]));
            }
            JobState::Outdated if is_program => {}
            end => panic!("{is_program}: {end:?}"),
        }
        assert_eq!(tied_to(), by_hand);
        assert_eq!(street.objects().len(), 1, "{is_program}");
    }
}

/// Человек тянет ползунок: на каждый его шаг просить заново незачем. Отпустил — просят один раз.
#[test]
fn a_moving_hand_is_not_chased() {
    // Машина замерла дольше, чем длится покой, — рука для просьбы и правда остановилась, и проверять надо заново.
    let is_seen = (0..10).any(|_| drags_without_a_stop());
    assert!(is_seen, "машина всё время замирает");
}

/// Ответ — не замирала ли рука сама.
fn drags_without_a_stop() -> bool {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let pursued = customer.stands_on(DRAW, json!({}));
    bench.draws.wait_for_work();
    let mut db = -1.0;
    let mut moves = || {
        db -= 0.01;
        louder(&bench, db);
    };
    moves();
    bench.draws.open();
    let until_then = Instant::now() + LONG_ENOUGH;
    let mut longest = Duration::ZERO;
    while Instant::now() < until_then {
        let began = Instant::now();
        moves();
        std::thread::sleep(Duration::from_millis(20));
        longest = longest.max(began.elapsed());
    }
    let drawn = bench.drawn.load(Ordering::SeqCst);
    let is_steady = longest < CALM;
    assert!(drawn == 1 || !is_steady, "погнались за рукой: {drawn}");
    let end = customer.end_without_a_slip(&pursued);
    assert!(matches!(end, JobState::Done { .. }), "{end:?}");
    assert!(bench.drawn.load(Ordering::SeqCst) > drawn, "не повторили");
    is_steady
}

/// Постороннее правят без перерыва, чаще, чем длится покой: другая программа ставит метки. Устаревшую работу всё равно делают заново — её откладывают не дольше названного
/// срока, — и итог ложится, не дожидаясь, пока метки перестанут ставить.
#[test]
fn edits_without_a_pause_do_not_put_the_repeat_off_forever() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let pursued = customer.stands_on(DRAW, json!({}));
    bench.draws.wait_for_work();
    let first = placed_job(&pursued);
    louder(&bench, -3.0);
    let mut milliseconds = 0;
    let mut marks = || {
        milliseconds += 40;
        let at = Time::try_from_secs_f64(f64::from(milliseconds) / 1_000.0).unwrap();
        bench.person(EditorCommand::AddMarker { at });
        std::thread::sleep(Duration::from_millis(20));
    };
    marks();
    bench.draws.open();
    let until_then = Instant::now() + WELL_PAST_PATIENCE;
    while !customer.state(&pursued).is_over() {
        assert!(Instant::now() < until_then, "повтора так и не было");
        marks();
    }
    let end = customer.state(&pursued);
    assert!(matches!(end, JobState::Done { .. }), "{end:?}");
    assert_ne!(pursued.job(), Some(first));
}

/// Передумали между попытками или открыли другой проект: повтора не будет, и просьба говорит почему.
#[test]
fn nothing_is_repeated_when_there_is_no_more_need() {
    for what in ["stop", "project"] {
        let bench = Bench::new();
        let customer = Customer::of(&bench);
        let pursued = customer.stands_on(DRAW, json!({}));
        bench.draws.wait_for_work();
        let first = placed_job(&pursued);
        louder(&bench, -3.0);
        bench.draws.open();
        until("конца первой", || {
            bench.job(first).state.is_over()
        });
        match what {
            "stop" => customer.recalls(&pursued),
            _ => drop(bench.host.open(Opened::new(spoken_film().0)).unwrap()),
        }
        let end = customer.end_without_a_slip(&pursued);
        match what {
            "stop" => assert_eq!(end, JobState::Cancelled),
            _ => assert_eq!(why(&end), reasons::PROJECT_REPLACED),
        }
        std::thread::sleep(LONG_ENOUGH);
        assert_eq!(bench.drawn.load(Ordering::SeqCst), 1, "{what}");
        assert_eq!(customer.state(&pursued), end, "{what}");
    }
}

/// Просили о ветке, и повторяют о ней же, хотя смотрят другую. Ветку убрали, пока монтаж успокаивался, — просьба кончается и говорит почему.
#[test]
fn it_is_repeated_about_its_own_variant_and_ends_with_it() {
    for is_removed in [false, true] {
        let bench = Bench::new();
        let customer = Customer::of(&bench);
        let made = bench.acts(
            bench.owner,
            "variant.make",
            json!({ "name": "Try", "parent": 1 }),
        );
        let variant = VariantId(made.unwrap()["id"].as_u64().unwrap());
        bench.host.refuse_edits(NoEdits::Ending);
        let input = json!({ "loudness": -16.0, "variant": variant.0 });
        let action = customer.action(balance::BALANCE, "pursued", input);
        let pursued = Pursuit { variant, ..IN_MAIN };
        let pursued = customer.clerk.pursue(action, pursued);
        until("работы", || pursued.is_placed());
        let first = placed_job(&pursued);
        bench.goes_to(variant);
        adds_a_clip(&bench);
        bench.goes_to(VariantId::MAIN);
        bench.host.accept_edits(NoEdits::Ending);
        until("конца первой", || {
            bench.job(first).state.is_over()
        });
        assert_eq!(bench.job(first).state, JobState::Outdated);
        let main = bench.document();
        if is_removed {
            bench.removes(variant);
            assert_eq!(
                why(&customer.end_without_a_slip(&pursued)),
                reasons::VARIANT_NOT_FOUND
            );
        } else {
            let end = customer.end_without_a_slip(&pursued);
            assert!(matches!(end, JobState::Done { .. }), "{end:?}");
            let there = customer.session.view_in(bench.owner, variant).unwrap();
            assert_ne!(there.confirmed.settings().audio(), main.settings().audio());
        }
        assert!(bench.document() == main, "правили не ту ветку");
    }
}

/// Просьба вслед за другой тоже остаётся в силе: вход ей дала первая, а монтаж поменяли уже потом.
#[test]
fn what_follows_another_is_asked_again_too() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let first = customer.action(balance::BALANCE, "first", podcast());
    let first = customer.clerk.ask(first);
    let second = customer.action(DRAW, "second", Value::Null);
    let next = move |_: &Value| {
        let input = json!({});
        Some(Action { input, ..second })
    };
    let pursued = (customer.clerk).pursue_with_result_of(&first, next, IN_MAIN);
    bench.draws.wait_for_work();
    louder(&bench, -3.0);
    bench.draws.open();
    let end = customer.end_without_a_slip(&pursued);
    assert!(matches!(end, JobState::Done { .. }), "{end:?}");
    assert_eq!(bench.drawn.load(Ordering::SeqCst), 2);
    until("ухода", || !customer.clerk.waiting_threads().1);
}

/// Кончилась работа — зовут того, кто этого ждал, чем бы она ни кончилась. А открыли другой проект — не зовут.
#[test]
fn whoever_waits_for_the_end_is_called_once() {
    for is_replaced in [false, true] {
        let bench = Bench::new();
        let customer = Customer::of(&bench);
        let ticket = customer.clerk.ask(customer.action(DRAW, "own", json!({})));
        bench.draws.wait_for_work();
        let (told, heard) = std::sync::mpsc::channel();
        let tell = move |state: &JobState| told.send(state.clone()).unwrap();
        customer.clerk.when_over(&ticket, tell);
        assert!(heard.try_recv().is_err(), "ещё не кончилась");
        if is_replaced {
            drop(bench.host.open(Opened::new(spoken_film().0)).unwrap());
        } else {
            customer.recalls(&ticket);
        }
        bench.draws.open();
        until("ухода", || !customer.clerk.waiting_threads().1);
        let calls: Vec<_> = heard.iter().collect();
        let expected: &[JobState] = if is_replaced {
            &[]
        } else {
            &[JobState::Cancelled]
        };
        assert_eq!(calls, expected);
    }
}
