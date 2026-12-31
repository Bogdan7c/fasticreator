//! Проба записи у настоящего помощника: он и правда считает, а его просят подождать, продолжить и уйти.
//!
//! Кодера с таким именем не бывает, поэтому видеоблок в стороне, и на любой машине проба кончается одинаково. Но сначала помощник рисует картинки для неё, и это
//! настоящая работа.
#![cfg(target_os = "linux")]

mod own_home;

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::{Duration, Instant},
};

/// Где помощнику держать кеш: так ему называет место редактор.
const CACHE_HOME: &str = "FASTICREATOR_CACHE";
/// Запас на занятую машину.
const PATIENCE: Duration = Duration::from_secs(60);
/// Столько помощник должен не тратить процессора, чтобы поверить, что он стоит.
const STILLNESS: Duration = Duration::from_secs(1);

struct Trial {
    helper: Child,
    input: Option<ChildStdin>,
    said: Receiver<Value>,
}

impl Trial {
    fn begin(home: &Path) -> Self {
        let mut helper = own_home::editor()
            .arg("--cache-helper")
            .env(CACHE_HOME, home)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = BufReader::new(helper.stdout.take().unwrap());
        let (tell, said) = channel();
        std::thread::spawn(move || {
            // Системные библиотеки иногда печатают в тот же канал своё.
            let lines = output.lines().map_while(Result::ok);
            let messages = lines.filter_map(|line| serde_json::from_str(&line).ok());
            messages.for_each(|message| drop(tell.send(message)));
        });
        let mut trial = Self {
            input: helper.stdin.take(),
            helper,
            said,
        };
        let recipe = json!({
            "coder": { "processor": "no_such_coder" },
            "rate": { "quality": "balanced" },
            "key_every": 1,
            "options": "",
        });
        trial.asks(&json!({ "kind": "check", "recipe": recipe }).to_string());
        trial
    }

    fn asks(&mut self, line: &str) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    /// Сколько процессора помощник потратил, в тиках.
    fn effort(&self) -> u64 {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.helper.id())).unwrap();
        // Имя программы в скобках, и пробелы в нём не считаются.
        let numbers = stat.rsplit(')').next().unwrap().split_whitespace();
        let spent = numbers.skip(11).take(2);
        spent.map(|ticks| ticks.parse::<u64>().unwrap()).sum()
    }

    /// Ждёт, пока помощник замрёт, и говорит, сколько он успел потратить. Итог в это время — ошибка: его просили подождать.
    fn stands_still(&self) -> u64 {
        let deadline = Instant::now() + PATIENCE;
        let mut before = self.effort();
        loop {
            assert!(Instant::now() < deadline, "он считает и на паузе");
            match self.said.recv_timeout(STILLNESS) {
                Ok(message) => assert!(message["progress"].is_number(), "на паузе: {message}"),
                Err(RecvTimeoutError::Disconnected) => panic!("помощник ушёл на паузе"),
                Err(RecvTimeoutError::Timeout) => {
                    let now = self.effort();
                    // До первого тика он мог ещё и не начать.
                    if now == before && now > 0 {
                        return now;
                    }
                    before = now;
                }
            }
        }
    }

    /// Чем кончилось и сколько раз до этого он сказал о ходе.
    fn ends(&self) -> (Value, usize) {
        let mut told = 0;
        loop {
            let message = self.said.recv_timeout(PATIENCE).unwrap();
            if !message["progress"].is_number() {
                return (message, told);
            }
            told += 1;
        }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        // Вышел сам — убивать некого.
        let _ = self.helper.kill();
        let _ = self.helper.wait();
    }
}

/// Папка кеша на время одной проверки.
struct Cache(std::path::PathBuf);

impl Cache {
    fn new(name: &str) -> Self {
        let name = format!("fasticreator-trial-helper-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Ответ последней пробы, который прочтёт окно.
    fn answer(&self) -> Option<Value> {
        let text = std::fs::read(self.0.join("recipe-check/last.json")).ok()?;
        Some(serde_json::from_slice(&text).unwrap())
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Начался показ, и пробу просят подождать. Она стоит, а не досчитывает; кончился — доходит до конца, и отказ кодера ложится ответом на диск.
#[test]
fn a_trial_gives_way_to_playback() {
    let cache = Cache::new("hold");
    let mut trial = Trial::begin(&cache.0);
    trial.asks("hold");
    let held = trial.stands_still();
    assert_eq!(cache.answer(), None);
    trial.asks("go");
    let (end, _) = trial.ends();
    assert_eq!(end, json!("finished"));
    let answer = cache.answer().unwrap();
    assert!(answer["answer"]["unfit"].is_string(), "{answer}");
    drop(trial.input.take());
    // Пауза пришлась на середину: было что досчитывать.
    assert!(held > 0);
}

/// Пробу остановили посреди счёта. Она уходит сразу, говорит, что её остановили, и ответа не оставляет.
#[test]
fn a_trial_told_to_leave_does_not_answer() {
    let cache = Cache::new("leave");
    let mut trial = Trial::begin(&cache.0);
    let first = trial.said.recv_timeout(PATIENCE).unwrap();
    assert!(first["progress"].is_number(), "о ходе ни слова: {first}");
    drop(trial.input.take());
    let (end, _) = trial.ends();
    assert_eq!(end, json!("cancelled"));
    assert_eq!(cache.answer(), None);
}
