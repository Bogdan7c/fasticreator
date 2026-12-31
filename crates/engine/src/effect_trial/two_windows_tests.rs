//! Одна папка итогов и две настоящие программы: вторая — этот же файл проверок, запущенный ещё раз.
use super::{
    Judge, Outcome,
    process::HelperJudge,
    records::{Attempt, Record, Records},
};
use crate::{
    helpers::Alone,
    test_support::{TempDir, sample_effect},
};
use effect_catalog::Effect;
use media_engine::effect_cost::EffectCost;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

/// Папка итогов, которую вторая программа делит с первой.
const SHARED: &str = "FASTICREATOR_TEST_TRIALS";
const SECOND: &str = "effect_trial::two_windows_tests::the_second_window";
const CARD: &str = "Test card (RADV) 1/2";
/// Сколько второй программе хватает, чтобы дойти от прочитанной записи до замка. Не успеет — проверка ничего не докажет, но и не соврёт.
const REACHES_THE_LOCK: Duration = Duration::from_millis(500);

fn flare() -> Arc<Effect> {
    Arc::clone(sample_effect().settings().unwrap().effect())
}

/// Обе программы проверяют один эффект. Вторая прочла «проба начата» и идёт смотреть, жив ли помощник первой. Тот в это время записал успех и ушёл. Успех остаётся
/// успехом: прочитанное до него его не отменяет.
#[test]
fn a_success_written_by_one_window_is_not_undone_by_another() {
    let home = TempDir::new("two-windows");
    let records = Records::new(home.path().to_owned(), CARD);
    let print = flare().fingerprint();
    records
        .write(print, &Record::Started(Attempt::new()))
        .unwrap();
    // Канал вместо файла замка: кто откроет его, встанет, пока его не откроют с другого конца. Так вторая программа остановится ровно между чтением и замком.
    let gate = records.path(print).with_file_name("lock");
    let made = Command::new("mkfifo").arg(&gate).status().unwrap();
    assert!(made.success());
    let mut second = Command::new(std::env::current_exe().unwrap())
        .args([SECOND, "--exact", "--ignored", "--nocapture"])
        .env(SHARED, home.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(second.stderr.take().unwrap()).lines();
    assert!(said.any(|line| line.unwrap() == "looks"), "она не началась");
    std::thread::sleep(REACHES_THE_LOCK);
    let passed = Record::Finished(Outcome::Passed(EffectCost::BUILT_IN));
    records.write(print, &passed).unwrap();
    let opened = File::open(&gate).unwrap();
    let rest: Vec<_> = said.map(Result::unwrap).collect();
    drop(opened);
    assert!(second.wait().unwrap().success(), "{rest:#?}");
    assert_eq!(records.read(print).unwrap(), Some(passed));
}

#[test]
#[ignore = "вторая программа: её запускает соседняя проверка"]
fn the_second_window() {
    let home = PathBuf::from(std::env::var_os(SHARED).unwrap());
    // Помощник здесь ни к чему: итог уже есть, и второй раз пробовать незачем.
    let judge = HelperJudge::by_script(&home, &flare(), "exit 1");
    eprintln!("looks");
    let judged = judge.judge(&flare(), &Alone::default());
    assert_eq!(judged, Ok(Outcome::Passed(EffectCost::BUILT_IN)));
}
