//! События: порядок, ограниченная очередь, разрыв, продолжение и чужие глаза.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::{num::NonZeroUsize, sync::Arc, time::Duration};

fn few_events(waiting: usize, kept: usize) -> Hub {
    let mut few = limits();
    few.events.waiting = NonZeroUsize::new(waiting).unwrap();
    few.events.kept = kept;
    hub_with(few)
}

fn reader(hub: &mut Hub, topics: &[Topic]) -> Link {
    let sees = vec![
        allow(Right::ReadProject),
        allow(Right::ReadContent),
        allow(Right::ReadTelemetry),
    ];
    let link = join_guest(hub, "reader", sees, at(0));
    listen(hub, link, topics, at(0));
    link
}

fn numbers(batch: &Batch) -> Vec<u64> {
    numbers_of(&batch.events)
}

fn numbers_of(events: &[std::sync::Arc<Event>]) -> Vec<u64> {
    let numbers = events.iter().map(|event| event.number.0);
    numbers.collect()
}

/// Клиент не успевает: мимолётное уступает место важному, и только когда уступать нечему, приходит разрыв.
#[test]
fn passing_news_gives_way_to_important_news() {
    let mut hub = few_events(4, 100);
    let link = reader(&mut hub, &[Topic::Document, Topic::Playback]);
    for position in 0..100 {
        hub.publish(from_kernel(playback(position)), at(0));
    }
    let important: Vec<u64> = (1..=3)
        .map(|revision| hub.publish(from_kernel(edited(1, revision)), at(0)).0)
        .collect();
    let latest = hub.publish(from_kernel(playback(100)), at(0));
    let heard = hear(&mut hub, link, at(0));
    assert_eq!(heard.gap, None);
    let expected: Vec<u64> = important.iter().copied().chain([latest.0]).collect();
    assert_eq!(numbers(&heard), expected, "важное цело, показ — последний");
    assert_eq!(heard.thinned, 100, "прореженное сосчитано");

    for revision in 4..=8 {
        hub.publish(from_kernel(edited(1, revision)), at(0));
    }
    let last = hub.publish(from_kernel(playback(101)), at(0));
    let heard = hear(&mut hub, link, at(0));
    let gap = heard.gap.unwrap();
    assert_eq!((gap.lost, gap.topics), (Some(5), vec![Topic::Document]));
    assert_eq!(gap.resume_after.0 + 1, last.0);
    assert_eq!(numbers_of(&heard.events), [last.0]);
}

/// Показ остановили, и следующего состояния не будет. Сотня кадров не вытесняет эту новость: клиент навсегда
/// остался бы с «играет».
#[test]
fn the_last_state_is_not_pushed_out_by_frames() {
    let mut hub = few_events(4, 100);
    let topics = [Topic::Playback, Topic::Frames, Topic::Jobs, Topic::Document];
    let link = reader(&mut hub, &topics);
    let paused = hub.publish(from_kernel(playback(7)), at(0));
    let order = JobOrder::new("media.probe", Priority::Background);
    let job = hub.order_own_job(order, at(0)).unwrap();
    let run = hub.start_job(job, at(0)).unwrap();
    let running = hub.last_event();
    for _ in 0..100 {
        hub.publish(from_kernel(frame(1)), at(0));
    }
    let heard = hear(&mut hub, link, at(0));
    assert_eq!(heard.gap, None);
    let last = heard.told_up_to.0;
    let expected = [paused.0, running.0, last - 1, last];
    assert_eq!(numbers(&heard), expected, "оба состояния и последние кадры");
    assert_eq!(heard.thinned, 99, "98 кадров и «в очереди»");

    // Важного столько, что состоянию места нет. Молча его не выбрасывают: это разрыв, и в снимке оно есть.
    for revision in 1..=4 {
        hub.publish(from_kernel(edited(1, revision)), at(0));
    }
    hub.publish(from_kernel(playback(8)), at(0));
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert_eq!(gap.topics, [Topic::Document, Topic::Playback]);
    assert_eq!(gap.lost, Some(5));
    let snapshot = hub.snapshot(link, at(0)).unwrap();
    assert_eq!(snapshot.playback[&VariantId(1)], Value::from(8));
    drop(run);
}

/// Пока клиента не было, показ остановили, а работа началась. Важным событием это не стало, но состояние у клиента
/// обязано быть нынешним.
#[test]
fn the_current_state_is_told_after_a_break() {
    let mut hub = few_events(100, 100);
    let topics = [Topic::Playback, Topic::Jobs, Topic::Document];
    let link = reader(&mut hub, &topics);
    hub.publish(from_kernel(playback(1)), at(0));
    let order = JobOrder::new("media.probe", Priority::Background);
    let over = hub.order_own_job(order.clone(), at(0)).unwrap();
    let known = hear(&mut hub, link, at(0)).told_up_to;

    hub.publish(from_kernel(playback(2)), at(1));
    let edit = hub.publish(from_kernel(edited(1, 1)), at(1));
    let paused = hub.publish(from_kernel(playback(3)), at(1));
    let going = hub.order_own_job(order, at(1)).unwrap();
    let queued = hub.last_event();
    let run = hub.start_job(over, at(1)).unwrap();
    let result = Outcome::Done(None);
    let settled = hub.finish_job(run, result, &InputVersions::new(), at(1));
    assert_eq!(settled, Settled::Accepted);
    let done = hub.last_event();

    listen_after(&mut hub, link, &topics, known, at(2));
    let heard = hear(&mut hub, link, at(2));
    assert_eq!(heard.gap, None);
    let expected = [edit.0, paused.0, queued.0, done.0];
    assert_eq!(numbers(&heard), expected, "по порядку и без лишнего");
    let states: Vec<(JobId, bool)> = bodies(&heard)
        .into_iter()
        .filter_map(|body| match body {
            EventBody::Job { job } => Some((job.id, job.state.is_over())),
            _ => None,
        })
        .collect();
    assert_eq!(states, [(going, false), (over, true)]);
}

#[test]
fn a_reader_takes_as_much_as_it_asks_for() {
    let mut hub = few_events(100, 100);
    let link = reader(&mut hub, &[Topic::Document, Topic::Playback]);
    let mut expected = Vec::new();
    for step in 1..=10 {
        expected.push(hub.publish(from_kernel(edited(1, step)), at(0)).0);
        expected.push(hub.publish(from_kernel(playback(step)), at(0)).0);
    }
    let mut heard = Vec::new();
    loop {
        let batch = hub.read_events(link, 3, at(0)).unwrap();
        heard.extend(numbers(&batch));
        assert_eq!(batch.told_up_to.0, *heard.last().unwrap());
        if !batch.has_more {
            break;
        }
    }
    assert_eq!(heard, expected, "две очереди читаются как одна");
}

/// Между чтением снимка и подпиской проходит время. Случившееся за него не пропадает.
#[test]
fn nothing_is_lost_between_the_snapshot_and_the_subscription() {
    let mut hub = few_events(100, 100);
    let link = join_guest(&mut hub, "late", vec![allow(Right::ReadProject)], at(0));
    hub.publish(from_kernel(edited(1, 1)), at(0));
    let snapshot = hub.snapshot(link, at(0)).unwrap();
    let missed = hub.publish(from_kernel(edited(1, 2)), at(0));
    hub.publish(from_kernel(playback(1)), at(0));
    listen_after(&mut hub, link, &[Topic::Document], snapshot.event, at(0));
    let next = hub.publish(from_kernel(edited(1, 3)), at(0));
    let heard = hear(&mut hub, link, at(0));
    assert_eq!(heard.gap, None);
    assert_eq!(numbers(&heard), [missed.0, next.0]);
}

#[test]
fn what_is_no_longer_remembered_is_called_a_gap() {
    let mut hub = few_events(100, 3);
    let link = reader(&mut hub, &[Topic::Document]);
    let seen = hub.publish(from_kernel(edited(1, 1)), at(0));
    for revision in 2..=5 {
        hub.publish(from_kernel(edited(1, revision)), at(0));
    }
    let gap = |hub: &mut Hub, after| {
        listen_after(hub, link, &[Topic::Document], after, at(0));
        let heard = hear(hub, link, at(0));
        (heard.gap, numbers_of(&heard.events))
    };
    let last = hub.last_event();
    let (lost, told) = gap(&mut hub, seen);
    let lost = lost.unwrap();
    assert_eq!((lost.lost, lost.resume_after), (None, last));
    assert!(lost.topics.contains(&Topic::Document));
    assert!(told.is_empty(), "половину истории не досказывают");
    // Последние три ещё помнятся.
    let (lost, told) = gap(&mut hub, EventNumber(seen.0 + 1));
    assert_eq!((lost, told.len()), (None, 3));
    // Номер, которого ещё не было, клиент принёс из другого запуска.
    let (lost, _) = gap(&mut hub, EventNumber(last.0 + 1000));
    assert_eq!(lost.unwrap().resume_after, last);
}

/// Права сменились между снимком и подпиской, а запись об этом уже вытеснена. Клиент на вести о клиентах не
/// подписывался, но узнать обязан: иначе он жил бы со старыми правами.
#[test]
fn a_missed_change_of_rights_is_never_silent() {
    let mut hub = few_events(100, 2);
    let owner = join_owner(&mut hub, at(0));
    let sees = || vec![allow(Right::ReadProject)];
    let link = join_guest(&mut hub, "late", sees(), at(0));
    let snapshot = hub.snapshot(link, at(0)).unwrap();
    hub.set_rights(owner, &connector("late"), rights(sees()), at(0))
        .unwrap();
    listen_after(&mut hub, link, &[Topic::Document], snapshot.event, at(0));
    let heard = hear(&mut hub, link, at(0));
    let told = EventBody::RightsChanged {
        of: link.client(),
        grants: sees(),
    };
    assert_eq!((heard.gap.clone(), bodies(&heard)), (None, vec![&told]));

    for revision in 1..=2 {
        hub.publish(from_kernel(edited(1, revision)), at(0));
    }
    listen_after(&mut hub, link, &[Topic::Document], snapshot.event, at(0));
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert!(gap.topics.contains(&Topic::Clients));
}

/// Предел держит память, а не число строк: одна правка тысячи клипов заменяет тысячу мелких.
#[test]
fn a_huge_event_counts_as_many() {
    let mut hub = few_events(10, 10);
    let link = reader(&mut hub, &[Topic::Document]);
    let mass = |clips: u64| {
        let touched = (0..clips).map(|id| Touched {
            object: ObjectId::Clip(id),
            place: Place::root(VariantId(1)),
            change: Change::Changed,
            properties: Vec::new(),
        });
        from_kernel(EventBody::Edited {
            variant: VariantId(1),
            revision: Revision(1),
            label: String::new(),
            touched: touched.collect(),
            from_variant: None,
        })
    };
    let first = hub.publish(mass(4), at(0));
    hub.publish(mass(4), at(0));
    assert_eq!(hear(&mut hub, link, at(0)).events.len(), 2);
    hub.publish(mass(4), at(0));
    hub.publish(mass(5), at(0));
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert_eq!(gap.lost, Some(2), "вместе они не поместились");
    listen_after(&mut hub, link, &[Topic::Document], first, at(0));
    assert!(hear(&mut hub, link, at(0)).gap.is_some(), "и не хранятся");
}

/// Переполнение чужими событиями не должно выглядеть разрывом: по нему видно было бы чужую работу.
#[test]
fn hidden_events_leave_no_trace_but_the_number() {
    let mut hub = few_events(4, 100);
    let mut mine = allow(Right::ReadProject);
    mine.scope.variants = vec![VariantId(2)];
    mine.scope.project = Some(project());
    let link = join_guest(&mut hub, "branch", vec![mine], at(0));
    listen(&mut hub, link, &EVERY_TOPIC, at(0));
    let start = hear(&mut hub, link, at(0)).told_up_to;
    for revision in 0..50 {
        hub.publish(from_kernel(edited(1, revision)), at(0));
    }
    let own = hub.publish(from_kernel(edited(2, 1)), at(0));
    let deep = EventBody::Diagnostic {
        reading: Value::from("queue"),
    };
    let last = hub.publish(from_kernel(deep), at(0));
    let heard = hear(&mut hub, link, at(0));
    assert_eq!((heard.gap.clone(), heard.thinned), (None, 0));
    assert_eq!(numbers(&heard), [own.0]);
    assert_eq!(own.0, start.0 + 51, "номера общие, и дырка в них видна");
    assert_eq!(heard.told_up_to, last);
    let EventBody::Edited { label, .. } = &heard.events[0].body else {
        panic!("это правка");
    };
    assert_eq!(label, "", "название правки — содержимое, права на него нет");
}

/// Право могут забрать, пока событие ждёт в очереди.
#[test]
fn rights_are_checked_again_when_events_are_shown() {
    let mut hub = few_events(100, 100);
    let mut until = allow(Right::ReadTelemetry);
    until.scope.until = Some(START + 5);
    let link = join_guest(&mut hub, "meter", vec![until], at(0));
    listen(&mut hub, link, &[Topic::Frames], at(0));
    hub.publish(from_kernel(frame(1)), at(1));
    let last = hub.publish(from_kernel(frame(1)), at(1));
    let first = hub.read_events(link, 1, at(2)).unwrap();
    assert_eq!((first.events.len(), first.has_more), (1, true));
    let rest = hear(&mut hub, link, at(5));
    // Из накопленного не осталось ничего — только весть о том, что права больше нет.
    assert!(matches!(
        rest.events.as_slice(),
        [only] if matches!(only.body, EventBody::RightsChanged { .. })
    ));
    assert_eq!(rest.told_up_to, rest.events[0].number);
    assert!(rest.told_up_to > last);

    // Глубокую запись видит только тот, у кого есть право и на неё.
    let shallow = reader(&mut hub, &[Topic::Diagnostics]);
    let deep = join_guest(
        &mut hub,
        "engineer",
        vec![allow(Right::ReadTelemetry), allow(Right::ReadDeep)],
        at(5),
    );
    listen(&mut hub, deep, &[Topic::Diagnostics], at(5));
    let reading = EventBody::Diagnostic {
        reading: Value::from("passes"),
    };
    let capture = from_kernel(reading).needing(Right::ReadDeep);
    hub.publish(capture, at(5));
    assert_eq!(hear(&mut hub, shallow, at(5)).events.len(), 0);
    assert_eq!(hear(&mut hub, deep, at(5)).events.len(), 1);
}

/// О настройках узнаёт тот, кому их открыли, и ровно до тех пор, пока право не отобрали.
#[test]
fn news_of_the_settings_needs_its_own_right() {
    let mut hub = hub();
    let changed = || {
        from_kernel(EventBody::SettingsChanged {
            version: 2,
            names: vec!["noise.strength".to_owned()],
        })
    };
    let topics = [Topic::Settings];
    let curious = join_guest(&mut hub, "curious", vec![allow(Right::ReadProject)], at(0));
    let own = vec![allow(Right::ReadSettings)];
    let panel = join_guest(&mut hub, "panel", own, at(0));
    listen(&mut hub, curious, &topics, at(0));
    listen(&mut hub, panel, &topics, at(0));
    hub.publish(changed(), at(1));
    assert_eq!(hear(&mut hub, curious, at(1)).events, []);
    assert_eq!(hear(&mut hub, panel, at(1)).events.len(), 1);

    let panel_name = ConnectorId::new("panel").unwrap();
    hub.publish(changed(), at(2));
    hub.set_rights_by_program(&panel_name, Rights::default(), at(2));
    let heard = hear(&mut hub, panel, at(2)).events;
    let is_about_settings = |event: &Arc<Event>| event.body.topic() == Topic::Settings;
    assert!(!heard.iter().any(is_about_settings), "{heard:?}");
}

/// На полках лежит то, что человек назвал сам, поэтому о них узнаёт тот, кому открыто содержимое проекта, и не по одному варианту:
/// полки у всех проектов общие.
#[test]
fn news_of_the_shelves_needs_the_right_to_content() {
    let mut hub = hub();
    let topics = [Topic::Shelves];
    let within_a_variant = Grant {
        scope: Scope {
            variants: vec![VariantId(1)],
            ..Scope::default()
        },
        ..allow(Right::ReadContent)
    };
    let reader = join_guest(&mut hub, "reader", vec![allow(Right::ReadContent)], at(0));
    let shut = [
        join_guest(&mut hub, "curious", vec![allow(Right::ReadProject)], at(0)),
        join_guest(&mut hub, "narrow", vec![within_a_variant], at(0)),
    ];
    for link in shut.into_iter().chain([reader]) {
        listen(&mut hub, link, &topics, at(0));
    }
    let changed = EventBody::ShelfChanged {
        version: 2,
        shelf: ShelfName::Curves,
        items: Some(vec![ShelfItem {
            effect: None,
            name: "Snappy".to_owned(),
        }]),
    };
    hub.publish(from_kernel(changed), at(1));
    for link in shut {
        assert_eq!(hear(&mut hub, link, at(1)).events, []);
    }
    assert_eq!(hear(&mut hub, reader, at(1)).events.len(), 1);
}

#[test]
fn a_subscription_names_the_topics_it_cannot_open() {
    let mut hub = hub();
    let sees = vec![allow(Right::ReadProject)];
    let link = join_guest(&mut hub, "viewer", sees, at(0));
    let wanted = Subscribe {
        topics: EVERY_TOPIC.to_vec(),
        after: None,
    };
    let answer = hub.subscribe(link, &wanted, at(0)).unwrap();
    let closed = [
        Topic::Frames,
        Topic::Clients,
        Topic::Diagnostics,
        Topic::Settings,
        Topic::Shelves,
    ];
    assert_eq!(answer.closed, closed);
    let owner = join_owner(&mut hub, at(0));
    let answer = hub.subscribe(owner, &wanted, at(0)).unwrap();
    assert_eq!(answer.closed, []);

    hub.unsubscribe(link).unwrap();
    let refusal = code(hub.read_events(link, 1, at(0)));
    let expected = reasons::NOT_SUBSCRIBED.to_owned();
    assert_eq!(refusal, (RefusalCode::NotFound, expected));
}

/// Клиент ждёт новостей вне замка ядра и просыпается от первой же, даже если она пришла до ожидания.
#[test]
fn a_waiting_client_is_woken() {
    let hub = std::sync::Mutex::new(hub());
    let mut connected = {
        let sees = vec![allow(Right::ReadProject)];
        let arrival = arrival("sleeper", guest("sleeper"));
        let mut hub = hub.lock().unwrap();
        hub.load_rights(&connector("sleeper"), rights(sees), at(0))
            .unwrap();
        hub.connect(arrival, at(0)).unwrap()
    };
    listen(
        &mut hub.lock().unwrap(),
        connected.link,
        &[Topic::Document],
        at(0),
    );
    assert!(!connected.ear.wait_for_news(Duration::from_millis(1)));
    hub.lock()
        .unwrap()
        .publish(from_kernel(edited(1, 1)), at(0));
    assert!(connected.ear.wait_for_news(Duration::from_secs(60)));
    assert!(!connected.ear.has_news(), "об одном событии будят раз");
    hear(&mut hub.lock().unwrap(), connected.link, at(0));
    std::thread::scope(|threads| {
        let listening = threads.spawn(|| connected.ear.wait_for_news(Duration::from_secs(60)));
        hub.lock()
            .unwrap()
            .publish(from_kernel(edited(1, 2)), at(0));
        assert!(listening.join().unwrap());
    });
    let heard = hear(&mut hub.lock().unwrap(), connected.link, at(0));
    assert_eq!(heard.events.len(), 1);
}

/// Счёт запуска начинается не с нуля. Номер другого запуска — раньше начала счёта или дальше последнего — получает разрыв:
/// что после него случилось, здесь не знают.
#[test]
fn a_number_from_another_run_is_answered_with_a_gap() {
    let mut hub = hub();
    hub.count_events_from(EventNumber(100));
    let grants = [Right::ReadProject].map(allow);
    let link = join_guest(&mut hub, "reader", grants.to_vec(), at(0));
    hub.publish(from_kernel(edited(1, 1)), at(0));
    let last = hub.last_event();
    assert!(hub.is_before_counting(EventNumber(99)));
    assert!(!hub.is_before_counting(EventNumber(100)));
    for foreign in [EventNumber(0), EventNumber(99), EventNumber(last.0 + 1)] {
        listen_after(&mut hub, link, &[Topic::Document], foreign, at(1));
        let gap = hear(&mut hub, link, at(1)).gap;
        assert_eq!(gap.map(|gap| gap.resume_after), Some(last), "{foreign:?}");
    }
    // Начало счёта — свой номер: с него досказывают всё по порядку.
    listen_after(&mut hub, link, &[Topic::Document], EventNumber(100), at(1));
    let heard = hear(&mut hub, link, at(1));
    assert_eq!(heard.gap, None);
    let numbers: Vec<_> = heard.events.iter().map(|event| event.number).collect();
    assert!(last.0 > 101, "{last:?}");
    assert_eq!(numbers.last(), Some(&last), "{numbers:?}");
}

/// Весть о новой личности проекта не пропадает вместе с очередью и с памятью ядра: её называет сам разрыв. После другого
/// проекта прежнее переименование уже ни о чём.
#[test]
fn a_gap_names_the_identity_the_news_it_dropped_told_of() {
    let mut hub = few_events(3, 3);
    let link = reader(&mut hub, &[Topic::Document]);
    let renamed = ProjectId::new("copy").unwrap();
    let seen = hub.publish(from_kernel(edited(1, 1)), at(0));
    hear(&mut hub, link, at(0));
    let body = EventBody::ProjectRenamed {
        project: renamed.clone(),
    };
    hub.publish(from_kernel(body), at(0));
    for revision in 2..=8 {
        hub.publish(from_kernel(edited(1, revision)), at(0));
    }
    // Не успевающему.
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert_eq!(gap.renamed.as_ref(), Some(&renamed));
    // Вернувшемуся за забытым.
    listen_after(&mut hub, link, &[Topic::Document], seen, at(0));
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert_eq!(gap.renamed, Some(renamed));
}

/// Проект записали копией и тут же открыли другой. Весть о копии смена выбрасывает вместе со всем прежним, и чем прежний
/// проект стал, называет сам разрыв: и тому, кто не дочитал, и тому, кто вернулся за пропущенным.
#[test]
fn a_gap_about_a_switch_names_what_the_former_project_had_become() {
    let mut hub = hub();
    let link = reader(&mut hub, &[Topic::Document]);
    let seen = hub.publish(from_kernel(edited(1, 1)), at(0));
    hear(&mut hub, link, at(0));
    let [film, copy, again, other] =
        ["film", "copy", "again", "other"].map(|name| ProjectId::new(name).unwrap());
    hub.rename_project(film.clone(), copy.clone(), Cause::kernel(), at(0));
    hub.rename_project(copy.clone(), again.clone(), Cause::kernel(), at(0));
    hub.replace_project(&other, at(0));
    let renamings = |gap: &Gap| -> Vec<(ProjectId, ProjectId)> {
        let pairs = gap.renamings.iter();
        pairs
            .map(|own| (own.from.clone(), own.to.clone()))
            .collect()
    };
    let whole = [(film, copy.clone()), (copy, again)];
    // Не дочитавшему.
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert_eq!(gap.project.as_ref(), Some(&other));
    assert_eq!(renamings(&gap), whole);
    assert!(gap.renamings.iter().all(|own| own.at > seen));
    // Вернувшемуся за пропущенным.
    listen_after(&mut hub, link, &[Topic::Document], seen, at(0));
    let gap = hear(&mut hub, link, at(0)).gap.unwrap();
    assert_eq!(renamings(&gap), whole);
}
