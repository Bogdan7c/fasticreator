//! Каждое обращение записи к диску по очереди отказывает, молчит, отвечает неправду, и на каждом же программы не становится. Глазами такое не перебрать: между двумя соседними обращениями
//! сказанное лежит то в памяти, то в двух файлах сразу.
use super::{
    losses::{Bench, sound_of},
    *,
};
use crate::recording::{
    OfShown,
    stand::{BadDisk, Mishap, samples_in},
    unfinished::{restore, unfinished_in},
};
use std::{collections::BTreeSet, sync::atomic::AtomicUsize};

/// Столько здесь ждут молчащий диск.
const SOON: Duration = Duration::from_millis(60);

/// Сколько отсчётов говорят в каждой записи.
const SAID: usize = 1100;

/// Сколько записей идёт разом. Не настройка: это доля машины, которую проверка берёт себе.
const SIDE_BY_SIDE: usize = 4;

fn rules(disk_answers_within: Duration) -> RecordingRules {
    RecordingRules {
        confirm_every: Duration::from_millis(15),
        lead_in: Duration::ZERO,
        disk_answers_within,
        ..RULES
    }
}

/// Проживает по записи на каждый номер, пока он не окажется больше, чем обращений было всего. `live` отвечает, случилось ли что-нибудь. Итог — сколько номеров перебрали.
fn through_every_call(live: impl Fn(usize) -> bool + Sync) -> usize {
    let (next, past_the_end) = (AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|scope| {
        for _ in 0..SIDE_BY_SIDE {
            scope.spawn(|| {
                while !past_the_end.load(Ordering::Acquire) {
                    if !live(next.fetch_add(1, Ordering::AcqRel)) {
                        past_the_end.store(true, Ordering::Release);
                    }
                }
            });
        }
    });
    next.load(Ordering::Acquire)
}

fn speaks(bench: &mut Bench) {
    bench.says(600);
    bench.is_heard();
    bench.says(SAID - 600);
    bench.is_heard();
}

fn sounds_in(home: &Path) -> Vec<PathBuf> {
    let folders = ["usual", "rescued"].map(|name| home.join(name));
    let entries = folders.iter().filter_map(|own| std::fs::read_dir(own).ok());
    let paths = entries.flatten().map(|entry| entry.unwrap().path());
    paths.filter(|path| path.is_file()).collect()
}

fn missing(found: &BTreeSet<usize>, said: usize) -> Vec<usize> {
    (0..said).filter(|number| !found.contains(number)).collect()
}

/// Одно обращение к диску не удалось, какое бы оно ни было. Всё сказанное — в файлах дубля или в тех, о которых сказано «осталось», и ничего не названо пропавшим. Потом диск всё-таки отвечает,
/// и от этого сказанного не убавляется.
#[test]
fn whatever_one_call_to_the_disk_does_the_words_are_in_a_named_file() {
    for mishap in [Mishap::Refuses, Mishap::Hangs, Mishap::Lies] {
        let tried = through_every_call(|number| {
            let note = format!("{mishap:?} на обращении {number}");
            let disk = BadDisk::default();
            disk.change(|own| own.at_call = Some((number, mishap)));
            let mut bench = Bench::on(disk, &format!("call-{mishap:?}-{number}"), rules(SOON));
            speaks(&mut bench);
            let phase = bench.ends();
            let parts: &[TakePart] = match &phase {
                RecordingPhase::Finished(take) => &take.parts,
                _ => &[],
            };
            let of_parts = parts.iter().flat_map(|part| sound_of(part, &note).0);
            let left = bench.recorder.left();
            // Не ответил диск, там ли ещё файл, — его называют на всякий случай.
            let of_left = left.iter().filter(|path| path.exists());
            let of_left = of_left.flat_map(|path| samples_in(path));
            let named = of_parts.chain(of_left).collect();
            let lacks = missing(&named, SAID);
            assert!(
                lacks.is_empty(),
                "{note}: {} {phase:?} {left:?}",
                lacks.len()
            );
            if mishap != Mishap::Lies {
                assert!(bench.recorder.lost().is_none(), "{note}: {phase:?}");
            }
            let is_reached = bench.disk.trouble().calls > number;
            bench.disk.change(|own| own.at_call = None);
            sleep(Duration::from_millis(10));
            let files = sounds_in(&bench.home);
            let after = files.iter().flat_map(|path| samples_in(path)).collect();
            assert!(missing(&after, SAID).is_empty(), "{note}: опоздавший ответ");
            is_reached
        });
        assert!(tried > 20, "{mishap:?}: перебирать было нечего");
    }
}

/// Программы не стало перед любым обращением к диску. Следующий запуск находит всё, что диск успел подтвердить.
#[test]
fn whenever_the_program_dies_what_the_disk_confirmed_comes_back() {
    let tried = through_every_call(|number| {
        let note = format!("не стало на обращении {number}");
        let mut bench = Bench::with(&format!("dies-{number}"), rules(LONG));
        bench
            .disk
            .change(|own| own.dies_at = Some(own.calls + number));
        speaks(&mut bench);
        bench.recorder.finish();
        let until = Instant::now() + LONG;
        while !bench.disk.trouble().hangs && !is_over(&bench.recorder.phase()) {
            assert!(Instant::now() < until, "{note}: запись не кончилась");
            sleep(Duration::from_millis(1));
        }
        let is_reached = bench.disk.trouble().hangs;
        let saved = bench.recorder.shared.saved.load(Ordering::Acquire) as usize;
        // Замки уходят вместе с программой, а эта ещё жива: смотрят на копию.
        let remains = scratch(&format!("remains-{number}"));
        for file in sounds_in(&bench.home) {
            let place = remains.join(file.strip_prefix(&bench.home).unwrap());
            std::fs::create_dir_all(place.parent().unwrap()).unwrap();
            std::fs::copy(&file, place).unwrap();
        }
        for folder in ["usual", "rescued"].map(|name| remains.join(name)) {
            for own in unfinished_in(&folder).unwrap() {
                let restored = restore(&own.path, &own.sign).unwrap();
                assert!(matches!(restored, OfShown::Done(_)), "{note}");
            }
        }
        // Читают так, как прочтёт любой проигрыватель: сколько обещает заголовок. Под рабочим именем остаётся только файл, в котором звука ещё не было.
        let whole = sounds_in(&remains).into_iter();
        let whole = whole.filter(|path| !shelf::is_working(path));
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
