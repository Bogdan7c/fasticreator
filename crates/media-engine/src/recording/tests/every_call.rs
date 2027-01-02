//! Каждое обращение записи к диску по очереди отказывает, молчит, отвечает неправду, и на каждом же программы не становится. Глазами такое не перебрать: между двумя соседними обращениями
//! сказанное лежит то в памяти, то в двух файлах сразу.
use super::{
    losses::{Bench, sound_of},
    *,
};
use crate::recording::{
    LastWord, Renamed,
    stand::{BadDisk, samples_in, samples_lost},
    unfinished::{restore, unfinished_in},
};
use free_place::test_support::every_call::{Calls, Mishap, through_every_call};
use std::collections::BTreeSet;

/// Столько здесь ждут молчащий диск.
const SOON: Duration = Duration::from_millis(60);

/// Сколько отсчётов говорят в каждой записи.
const SAID: usize = 1100;

fn rules(disk_answers_within: Duration) -> RecordingRules {
    RecordingRules {
        confirm_every: Duration::from_millis(15),
        lead_in: Duration::ZERO,
        disk_answers_within,
        ..RULES
    }
}

fn speaks(bench: &mut Bench) {
    bench.says(600);
    bench.is_heard();
    bench.says(SAID - 600);
    bench.is_heard();
}

fn sounds_in(home: &Path) -> Vec<PathBuf> {
    let files = files_in(home).into_iter();
    files
        .filter(|path| path.extension().is_some_and(|end| end == "wav"))
        .collect()
}

/// Звук и отметки рядом с ним.
fn files_in(home: &Path) -> Vec<PathBuf> {
    let folders = ["usual", "rescued"].map(|name| home.join(name));
    let entries = folders.iter().filter_map(|own| std::fs::read_dir(own).ok());
    let paths = entries.flatten().map(|entry| entry.unwrap().path());
    paths.filter(|path| path.is_file()).collect()
}

fn missing(found: &BTreeSet<usize>, said: usize) -> Vec<usize> {
    (0..said).filter(|number| !found.contains(number)).collect()
}

/// Что с файлом записи, пока в него пишут.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Whole,
    /// Его убрали из папки. Весь звук остался в открытом файле, и спасают его оттуда: другого исходника нет.
    Removed,
}

/// Одно обращение к диску не удалось, какое бы оно ни было. Всё сказанное — в файлах дубля или в тех, о которых сказано «осталось», и ничего не названо пропавшим. Потом диск всё-таки отвечает,
/// и от этого сказанного не убавляется.
#[test]
fn whatever_one_call_to_the_disk_does_the_words_are_in_a_named_file() {
    for mishap in [Mishap::Refuses, Mishap::Hangs, Mishap::Lies] {
        one_call_goes_wrong(Fate::Whole, mishap);
    }
}

/// То же, когда файл ещё и пропал из папки. Повреждённую копию за дубль не выдают, а чего спасти не вышло, то названо пропавшим.
#[test]
fn whatever_one_call_does_a_lost_file_is_rescued_or_named() {
    for mishap in [Mishap::Refuses, Mishap::Hangs, Mishap::Lies] {
        one_call_goes_wrong(Fate::Removed, mishap);
    }
}

fn one_call_goes_wrong(fate: Fate, mishap: Mishap) {
    let tried = through_every_call(|number| {
        let note = format!("{fate:?}, {mishap:?} на обращении {number}");
        let disk = BadDisk::with(Calls::breaking(number, mishap));
        let name = format!("call-{fate:?}-{mishap:?}-{number}");
        // Терпение коротко, только когда диск и правда молчит: на занятой машине и здоровый отвечает не сразу, и это была бы уже вторая беда.
        let patience = match mishap {
            Mishap::Hangs => SOON,
            _ => LONG,
        };
        let mut bench = Bench::on(disk, &name, rules(patience));
        speaks(&mut bench);
        if fate == Fate::Removed {
            for path in bench.working() {
                std::fs::remove_file(path).unwrap();
            }
        }
        let phase = bench.ends();
        let parts: &[TakePart] = match &phase {
            RecordingPhase::Finished(take) => &take.parts,
            _ => &[],
        };
        // Верят самому звуку, а не обещанной длине: на месте сказанного могла остаться тишина.
        let of_parts = parts.iter().flat_map(|part| samples_in(&part.path));
        let left = bench.recorder.left();
        // Не ответил диск, там ли ещё файл, — его называют на всякий случай.
        let of_left = left.iter().filter(|path| path.exists());
        let of_left = of_left.flat_map(|path| samples_in(path));
        let named = of_parts.chain(of_left).collect();
        let lacks = missing(&named, SAID).len();
        let lost = bench.recorder.lost();
        if fate == Fate::Removed {
            // Спасти повисшее бывает неоткуда. Но и молчать об этом нельзя: пропавшее посчитано, а о файле, до которого диск не дал дотянуться, сказано «остался», и проверят это потом.
            let told = samples_lost(lost) as usize;
            let is_out_of_reach = left.iter().any(|path| !path.exists());
            assert!(
                lacks <= told || is_out_of_reach,
                "{note}: {lacks}, а сказано {told}: {phase:?}"
            );
            assert!(mishap == Mishap::Hangs || lacks == 0, "{note}: {lacks}");
            let is_reached = bench.disk.calls.made() > number;
            bench.disk.calls.heal();
            return is_reached;
        }
        assert!(lacks == 0, "{note}: {lacks} {phase:?} {left:?}");
        if mishap != Mishap::Lies {
            assert!(lost.is_none(), "{note}: {phase:?}");
        }
        let is_reached = bench.disk.calls.made() > number;
        bench.disk.calls.heal();
        sleep(Duration::from_millis(10));
        let files = sounds_in(&bench.home);
        let after = files.iter().flat_map(|path| samples_in(path)).collect();
        assert!(missing(&after, SAID).is_empty(), "{note}: опоздавший ответ");
        is_reached
    });
    assert!(tried > 20, "{mishap:?}: перебирать было нечего");
}

/// Программы не стало перед любым обращением к диску. Следующий запуск предлагает всё, что диск успел подтвердить: проекта эти записи ещё не видели, и имя у файла тут ничего не решает.
#[test]
fn whenever_the_program_dies_what_the_disk_confirmed_comes_back() {
    let tried = through_every_call(|number| {
        let note = format!("не стало на обращении {number}");
        let mut bench = Bench::with(&format!("dies-{number}"), rules(LONG));
        bench.disk.calls.dies_after(number);
        speaks(&mut bench);
        bench.recorder.finish();
        let until = Instant::now() + LONG;
        while !bench.disk.calls.is_dead() && !is_over(&bench.recorder.phase()) {
            assert!(Instant::now() < until, "{note}: запись не кончилась");
            sleep(Duration::from_millis(1));
        }
        let is_reached = bench.disk.calls.is_dead();
        let saved = bench.recorder.shared.saved.load(Ordering::Acquire) as usize;
        // Замки уходят вместе с программой, а эта ещё жива: смотрят на копию.
        let remains = scratch(&format!("remains-{number}"));
        for file in files_in(&bench.home) {
            let place = remains.join(file.strip_prefix(&bench.home).unwrap());
            std::fs::create_dir_all(place.parent().unwrap()).unwrap();
            std::fs::copy(&file, place).unwrap();
        }
        let mut offered = Vec::new();
        for folder in ["usual", "rescued"].map(|name| remains.join(name)) {
            for own in unfinished_in(&folder).unwrap() {
                offered.push(own.path.clone());
                let restored = restore(&own.path, &own.sign, &|_| LastWord::Go).unwrap();
                assert!(matches!(restored, Renamed::At(_)), "{note}");
            }
        }
        // Читают так, как прочтёт любой проигрыватель: сколько обещает заголовок. Под рабочим именем остаётся только файл, в котором звука ещё не было.
        let whole = sounds_in(&remains).into_iter();
        let whole = whole.filter(|path| !shelf::is_working(path));
        let whole: Vec<_> = whole.collect();
        assert_eq!(
            whole.len(),
            offered.len(),
            "{note}: предложили не всё: {offered:?}"
        );
        let whole = whole.into_iter();
        let found = whole.flat_map(|path| {
            let length = MediaTime::from_samples(promised(&path), losses::SLOW_RATE);
            sound_of(&TakePart::whole(path, length), &note).1
        });
        let number_of = |sample: f32| (sample * (1 << 23) as f32) as usize;
        let found = found.filter_map(|sample| number_of(sample).checked_sub(1));
        let lacks = missing(&found.collect(), saved);
        assert!(lacks.is_empty(), "{note}: {} из {saved}", lacks.len());
        std::fs::remove_dir_all(remains).unwrap();
        is_reached
    });
    assert!(tried > 15, "перебирать было нечего");
}

/// Сколько отсчётов обещает заголовок.
fn promised(path: &Path) -> i64 {
    let bytes = std::fs::read(path).unwrap();
    let length = bytes.get(52..56).map(|own| own.try_into().unwrap());
    length.map_or(0, |own| i64::from(u32::from_le_bytes(own) / 4))
}
