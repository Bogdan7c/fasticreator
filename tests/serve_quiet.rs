//! Служба без дела — настоящим отдельным процессом: сама по себе не просыпается, а чужую перемену на диске замечает сразу.
//!
//! О покое говорит система, а не часы: спящий поток не будят, как бы машина ни была занята.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::Client;
use service::*;
use std::{
    collections::BTreeMap,
    fs,
    process::Stdio,
    thread::sleep,
    time::{Duration, Instant},
};

/// Столько служба дочитывает своё после открытия.
const SETTLES: Duration = Duration::from_secs(4);
/// Столько смотрят на неё спящую. Редкие взгляды на диск за это время успевает сделать каждый сторож, и не раз: на коротком отрезке один лишний взгляд менял бы ответ.
const WATCHED: Duration = Duration::from_secs(20);
/// Больше пробуждений в секунду на всю программу не бывает: это уже опрос.
const MOST_PER_SECOND: f64 = 1.0;

/// Сколько раз засыпал каждый поток: {имя: раз}. Одинаковые имена складываются.
fn sleeps_of(program: u32) -> BTreeMap<String, u64> {
    let mut sleeps = BTreeMap::new();
    for task in fs::read_dir(format!("/proc/{program}/task")).unwrap() {
        // Поток мог кончиться, пока о нём читали.
        let Ok(status) = fs::read_to_string(task.unwrap().path().join("status")) else {
            continue;
        };
        let told = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .unwrap()
                .trim()
        };
        let times: u64 = told("voluntary_ctxt_switches:").parse().unwrap();
        *sleeps.entry(told("Name:").to_owned()).or_default() += times;
    }
    sleeps
}

#[test]
fn a_service_without_work_does_not_wake_up() {
    let machine = Machine::new("serve-quiet");
    let film = machine.film();
    let service = machine.serve(Some(&film));
    sleep(SETTLES);
    let before = sleeps_of(service.id());
    sleep(WATCHED);
    let after = sleeps_of(service.id());
    let mut woken: Vec<(f64, &str)> = after
        .iter()
        .map(|(name, times)| {
            // Поток мог и кончиться, и тогда его засыпаний в сумме больше нет.
            let times = times.saturating_sub(before.get(name).copied().unwrap_or_default());
            (times as f64 / WATCHED.as_secs_f64(), name.as_str())
        })
        .filter(|(often, _)| *often > 0.0)
        .collect();
    woken.sort_by(|one, other| other.0.total_cmp(&one.0));
    let all: f64 = woken.iter().map(|(often, _)| often).sum();
    assert!(
        all <= MOST_PER_SECOND,
        "просыпается {all:.1} раза в секунду: {woken:.1?}"
    );
}

/// Отключённые из другого процесса. Каждый отзыв — своя замена файла, и все идут подряд.
#[test]
fn connectors_turned_off_by_other_programs_are_out_within_a_second() {
    const GUESTS: usize = 6;
    /// Раньше список перечитывали раз в секунду; теперь отзыв доходит, как только файл заменили.
    const SOON: Duration = Duration::from_secs(1);
    let machine = Machine::new("serve-turned-off");
    let film = machine.film();
    let made: Vec<_> = (0..GUESTS)
        .map(|_| machine.connector(&["--level", "edit"]))
        .collect();
    let service = machine.serve(Some(&film));
    let guests: Vec<Client> = made
        .iter()
        .map(|own| service.connect(own).unwrap())
        .collect();
    guests
        .iter()
        .for_each(|guest| drop(guest.situation().unwrap()));
    let is_out = |guest: &Client| guest.situation().is_err();
    // По одному: сколько ждёт каждый.
    let (alone, together) = guests.split_at(GUESTS / 2);
    let mut waited: Vec<Duration> = Vec::new();
    for (guest, (id, _)) in alone.iter().zip(&made) {
        run(machine.command().args(["--connectors", "off", id]));
        let turned_off = Instant::now();
        wait("отключённый ушёл", || is_out(guest));
        waited.push(turned_off.elapsed());
    }
    waited.sort();
    // Середина, а не худший: занятая машина может придержать и саму программу.
    assert!(waited[waited.len() / 2] < SOON, "отзывы ждали {waited:?}");
    assert!(
        together.iter().all(|guest| !is_out(guest)),
        "остальных не отключали"
    );
    // И сразу несколькими программами: замены идут одна за другой, и ни одна не теряется.
    let others: Vec<_> = made[GUESTS / 2..]
        .iter()
        .map(|(id, _)| {
            let mut command = machine.command();
            command.args(["--connectors", "off", id]);
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            command.spawn().unwrap()
        })
        .collect();
    for other in others {
        assert!(ended(other).status.success());
    }
    let turned_off = Instant::now();
    wait("ушли все", || together.iter().all(is_out));
    let waited = turned_off.elapsed();
    assert!(
        waited < 5 * SOON,
        "последний ждал {waited:?}: чью-то замену пропустили"
    );
}
