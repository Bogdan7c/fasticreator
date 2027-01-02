//! Полный перебор: что, если именно это обращение к диску откажет, замолчит, вернёт порченое или программу остановят вокруг него.
//!
//! Чтением кода такого не увидеть: ошибка живёт не в строке, а между двумя. Случайные жизни ([`any_life`](super::any_life)) проверяют порядок действий, а здесь действия одни и те же, зато
//! ломают каждое обращение, до единого, и каждым способом ([`Fault`]).
//!
//! Закон после любого сбоя один:
//!
//! - работа, о которой программа сказала «сохранено», «лежит копией» или с которой молча закрылась, есть на диске, и следующий запуск её находит;
//! - что лежало на диске в миг остановки, не пропадает и потом, когда следующий запуск прибирает;
//! - чужой файл цел, пока человек не велел его заменить, и за свою работу чужое не выдают;
//! - того, что уже лежит в файле или от чего отказались, не предлагают, а если не узнали — говорят об этом.
//!
//! В обычном прогоне отказ и остановка достаются каждому обращению, а подмена, порча и молчание — первому такому же к каждому файлу: они долгие. Целиком идёт в `cargo xtask check`:
//! `FASTICREATOR_FAULT=Every cargo test every_fault`, один сбой — `FASTICREATOR_FAULT=Silent`, одно обращение — ещё и `FASTICREATOR_AT='film.fcreator.lock", nth: 4'`.
mod stage;

use super::*;
use crate::session::project::trial::{Fault, Plan, Trial};
use stage::{Broken, Stage, Story};
use std::{
    collections::BTreeMap,
    sync::Mutex,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Столько жизней идёт разом. Потоков у каждой хватает и своих.
const AT_ONCE: usize = 4;

/// Проживает сценарий начисто, а потом ещё раз на каждое обращение к диску и каждый сбой.
fn survives_every_fault(story: Story) {
    let clean = Stage::lives(story, None);
    assert!(clean.broken.is_none(), "и без сбоев: {:?}", clean.broken);
    let only = std::env::var("FASTICREATOR_FAULT").ok();
    let at = std::env::var("FASTICREATOR_AT").unwrap_or_default();
    let is_fault_wanted = |plan: &Plan| match only.as_deref() {
        Some("Every") => true,
        Some(only) => format!("{:?}", plan.fault).starts_with(only),
        None => !plan.fault.is_slow() || plan.at.is_first(),
    };
    let is_wanted = |plan: &Plan| is_fault_wanted(plan) && format!("{:?}", plan.at).contains(&at);
    let plans: Vec<_> = clean.faults.into_iter().filter(is_wanted).collect();
    let (next, missed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let broken = Mutex::new(Vec::<Broken>::new());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                while let Some(plan) = plans.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let life = Stage::lives(story, Some(plan.clone()));
                    if !life.has_met {
                        missed.fetch_add(1, Ordering::Relaxed);
                    }
                    broken.lock().unwrap().extend(life.broken);
                }
            });
        }
    });
    let broken = broken.into_inner().unwrap();
    let mut whys = BTreeMap::<String, Vec<String>>::new();
    for Broken { why, plan } in &broken {
        let at = plan
            .as_ref()
            .map_or_else(String::new, |plan| format!("{plan:?}"));
        whys.entry(why.clone()).or_default().push(at);
    }
    println!(
        "{story:?}: сбоев {}, до обращения не дошло {}, закон нарушен {}",
        plans.len(),
        missed.into_inner(),
        broken.len()
    );
    for (why, places) in &whys {
        println!("\n{why} — {} раз", places.len());
        places.iter().for_each(|place| println!("    {place}"));
    }
    assert!(broken.is_empty(), "{story:?}: {} нарушений", broken.len());
}

#[test]
fn saving_survives_every_fault() {
    survives_every_fault(Story::Saves);
}

#[test]
fn saving_in_a_new_place_survives_every_fault() {
    survives_every_fault(Story::SavesAs);
}

#[test]
fn autosave_and_closing_survive_every_fault() {
    survives_every_fault(Story::SavesItself);
}

#[test]
fn a_crash_and_the_next_launch_survive_every_fault() {
    survives_every_fault(Story::Crashes);
}

#[test]
fn a_refusal_to_keep_survives_every_fault() {
    survives_every_fault(Story::Declines);
}

#[test]
fn opening_their_version_survives_every_fault() {
    survives_every_fault(Story::OpensTheirs);
}
