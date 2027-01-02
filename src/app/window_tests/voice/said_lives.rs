//! Случайные жизни сказанного. Под окном — настоящий движок записи, подставные только звук и беды: диск молчит, а потом отказывает, устройство не открывается, не запускается или не отпускает,
//! под именем незаконченной записи ложится чужая, у программы отбирают право, окно закрывают посреди речи, гаснет вся система. Верно всегда одно и то же ([`law`]):
//! 1. каждый отсчёт, сказанный после конца отсчёта, стоит в проекте, либо его файл предложит следующий запуск, либо человеку сказали, что он потерян, и слова эти были ПОКАЗАНЫ. Потерять сказанное
//!    молча вправе только человек, который закрыл окно, зная об этом;
//!    и после каждого действия: убей программу прямо сейчас — и каждая запись с постоянным именем либо стоит в файле проекта на диске, либо её предложит следующий запуск;
//! 2. ответ «вернуть» возвращает ту запись, которую показали, и никакую другую, и в проект попадает она же;
//! 3. пока система держит устройство, знак микрофона горит, а начать новую запись оно не мешает дольше своего срока.
//!
//! О зерне и о том, как укорачивают цепочку, — в соседних [`lives`](super::lives). `FASTICREATOR_SAID_STEPS=0` оставляет от жизни один её конец.
mod law;
mod room;

use super::{
    lives::{number, shortest},
    *,
};
use crate::app::random_edits_tests::{Dice, side_by_side};
use document::atomic_file::test_support::just_before_settling;
use media_engine::recording::stand::{StandMicrophone, Sulk};
use room::Room;

/// Сколько жизней и действий проходят без переменных окружения. Не настройка: это объём самой проверки. Меньше числа [`endings`] брать нельзя: до части бед дело бы не дошло.
const LIVES: u64 = 36;
const STEPS: usize = 22;

/// Какую запись застают под показанным именем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Swap {
    /// Ту самую.
    Nothing,
    /// Чужую: легла, пока человек читал вопрос.
    Before,
    /// Ту же самую, но другая программа переписала её конец, не меняя ни длины, ни времени правки.
    Rewritten,
    /// Чужую: легла между последней сверкой и сменой имени.
    AtTheLastMoment,
    /// Чужую: легла под новое имя, когда запись уже вернули, а ввезти не успели.
    OnceRestored,
}

/// Что делает человек, когда окно о чём-то спрашивает при закрытии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// Остаётся, о чём бы ни спросили.
    Stays,
    /// Уходит, но ничего не теряет: правки сохраняет, а недописанного ждёт.
    Saves,
    /// Сначала соглашается потерять недописанное, а на вопросе о правках передумывает и остаётся.
    ChangesMind,
    /// Соглашается потерять недописанное и уходит.
    LetsGo,
}

/// Что случается, пока окно закрывается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meanwhile {
    Nothing,
    DiskAnswers,
    DiskRefuses,
}

/// Как закрывают окно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Leaving {
    answer: Answer,
    meanwhile: Meanwhile,
    /// Даёт ли система окну кадры. Свёрнутому — нет.
    is_drawn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// Человек: кнопка записи начинает и заканчивает, Escape отменяет отсчёт.
    Record,
    Escape,
    /// Он же говорит, пока его слушают: запись уже идёт, или он её начал и дождался.
    SpeaksUp,
    /// Он же сохраняет проект.
    Saves,
    /// Программа просит записать и остановить.
    Ask,
    Stop,
    RightTaken,
    RightBack,
    /// Говорят столько тысячных секунды.
    Say(usize),
    Frames(usize),
    /// Замолкает весь диск или только папка проекта.
    DiskFallsSilent {
        everywhere: bool,
    },
    /// Отвечает, но отказом.
    DiskRefuses,
    DiskAnswers,
    /// Система молчит об устройстве.
    DeviceSulks(Sulk),
    DeviceAnswers,
    /// О прежнем устройстве она молчит и дальше, а новое открыть даёт.
    DeviceAnswersOnlyAnew,
    /// Соседняя программа упала посреди записи, и файл её лежит в той же папке.
    NeighbourDies,
    /// Окно спросило о незаконченных: вернуть их или отложить.
    Restore(Swap),
    Later,
    Close(Leaving),
    /// Выключают компьютер. Диск отвечает через столько сотых секунды, если отвечает вообще.
    SystemEnds {
        disk_answers_after: Option<u64>,
    },
    /// Окно прячут или показывают. Кадры в спрятанном собирают, а до экрана они не доходят.
    Hides(bool),
    /// Проходит столько сотых секунды без единого кадра.
    Waits(u64),
}

const STAYS: Leaving = Leaving {
    answer: Answer::Stays,
    meanwhile: Meanwhile::Nothing,
    is_drawn: false,
};

fn sulk(dice: &mut Dice) -> Sulk {
    dice.pick(&[
        Sulk::Opening { is_heard: false },
        Sulk::Opening { is_heard: true },
        Sulk::Starting,
        Sulk::Closing,
    ])
}

fn leaving(dice: &mut Dice) -> Leaving {
    Leaving {
        answer: dice.pick(&[
            Answer::Stays,
            Answer::Stays,
            Answer::Saves,
            Answer::ChangesMind,
            Answer::LetsGo,
        ]),
        meanwhile: dice.pick(&[
            Meanwhile::Nothing,
            Meanwhile::DiskAnswers,
            Meanwhile::DiskRefuses,
        ]),
        is_drawn: dice.roll(2) == 0,
    }
}

fn swap(dice: &mut Dice) -> Swap {
    dice.pick(&[
        Swap::Nothing,
        Swap::Nothing,
        Swap::Before,
        Swap::Rewritten,
        Swap::AtTheLastMoment,
        Swap::OnceRestored,
    ])
}

fn next(dice: &mut Dice) -> Act {
    match dice.roll(47) {
        0..=3 => Act::Record,
        4 => Act::Escape,
        5..=7 => Act::Ask,
        8 | 9 => Act::Stop,
        10 => dice.pick(&[Act::RightTaken, Act::RightBack, Act::RightBack]),
        11..=18 => Act::Say(dice.pick(&[1, 40, 400, 1500])),
        19..=23 => Act::Frames(dice.pick(&[1, 1, 2, 6])),
        24 | 25 => Act::DiskFallsSilent {
            everywhere: dice.roll(3) == 0,
        },
        26 => Act::DiskRefuses,
        27..=29 => Act::DiskAnswers,
        30 => Act::DeviceSulks(sulk(dice)),
        31 => Act::DeviceAnswersOnlyAnew,
        32 | 33 => Act::DeviceAnswers,
        34 | 35 => Act::Restore(swap(dice)),
        36 => dice.pick(&[Act::Later, Act::Saves]),
        37 => Act::Close(leaving(dice)),
        38 | 39 => Act::NeighbourDies,
        40 | 41 => Act::Hides(dice.roll(3) == 0),
        _ => Act::Waits(dice.pick(&[2, 10, 30, 60])),
    }
}

/// Чем кончаются жизни: каждая — худшим, что уже случалось. Случайные действия до этого только меняют мир, в котором оно случится. Новой беде место здесь.
fn endings() -> Vec<Vec<Act>> {
    let silent = |everywhere| Act::DiskFallsSilent { everywhere };
    let leaves = |answer, meanwhile, is_drawn| {
        Act::Close(Leaving {
            answer,
            meanwhile,
            is_drawn,
        })
    };
    let (nothing, saves) = (Meanwhile::Nothing, Answer::Saves);
    let restored = |swap| {
        vec![
            Act::Stop,
            Act::NeighbourDies,
            Act::Frames(2),
            Act::Restore(swap),
        ]
    };
    vec![
        // Посреди речи молчит диск проекта или все, и окно закрывают.
        vec![
            Act::SpeaksUp,
            silent(false),
            Act::Say(400),
            leaves(saves, nothing, false),
        ],
        vec![
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            leaves(saves, nothing, false),
        ],
        // Молчал, а пока закрывались — отказал. Кадров при этом нет, и есть.
        vec![
            Act::Saves,
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            leaves(saves, Meanwhile::DiskRefuses, false),
        ],
        vec![
            Act::Saves,
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            leaves(saves, Meanwhile::DiskRefuses, true),
        ],
        // Отказал раньше, чем окно стали закрывать, а кадров с тех пор не было.
        vec![
            Act::Saves,
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            Act::Close(STAYS),
            Act::DiskRefuses,
            Act::Waits(60),
            leaves(saves, nothing, false),
        ],
        // То же, а окно спрятано: слова о пропаже собраны в кадр, которого никто не видел.
        vec![
            Act::Saves,
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            Act::DiskRefuses,
            Act::Hides(true),
            Act::Waits(60),
            Act::Frames(3),
            leaves(saves, nothing, false),
        ],
        // Файл дописался, а на монтаж ещё не встал. Кадры идут.
        vec![
            Act::Saves,
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            leaves(saves, Meanwhile::DiskAnswers, true),
        ],
        // Согласился потерять, передумал, а потом закрыл окно снова.
        vec![
            Act::DiskAnswers,
            Act::SpeaksUp,
            Act::Record,
            Act::Frames(6),
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            leaves(Answer::ChangesMind, nothing, false),
            leaves(saves, nothing, false),
        ],
        // Прежнюю запись диск держит, идёт отсчёт новой, и выключают компьютер.
        vec![
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            Act::Close(STAYS),
            Act::Record,
            Act::SystemEnds {
                disk_answers_after: Some(50),
            },
        ],
        // Молчат все папки, и выключают компьютер. Диск опомнился.
        vec![
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            Act::SystemEnds {
                disk_answers_after: Some(220),
            },
        ],
        // То же, но папки не молчат, а отказывают все до одной, и место освобождается уже под самый конец.
        vec![
            Act::SpeaksUp,
            silent(true),
            Act::Say(400),
            Act::DiskRefuses,
            Act::SystemEnds {
                disk_answers_after: Some(220),
            },
        ],
        // Звук уже идёт, а система об устройстве ещё не ответила.
        vec![
            Act::DeviceSulks(Sulk::Opening { is_heard: true }),
            Act::SpeaksUp,
            Act::Record,
        ],
        // Устройство не отпускают никогда: сказанное это не держит, и новую запись тоже.
        vec![
            Act::SpeaksUp,
            Act::DeviceSulks(Sulk::Closing),
            Act::Say(400),
            Act::Record,
            Act::Waits(60),
            Act::DeviceAnswersOnlyAnew,
            Act::SpeaksUp,
        ],
        // Система не ответила, слушает ли устройство.
        vec![
            Act::Record,
            Act::DeviceSulks(Sulk::Opening { is_heard: false }),
            Act::Frames(2),
            Act::Record,
            Act::Waits(60),
            Act::Frames(2),
            Act::DeviceAnswersOnlyAnew,
            Act::SpeaksUp,
        ],
        // Пустила и повисла.
        vec![
            Act::DeviceSulks(Sulk::Starting),
            Act::Record,
            Act::Waits(60),
            Act::Frames(2),
            Act::DeviceAnswersOnlyAnew,
            Act::SpeaksUp,
        ],
        // Кадр пришёл чуть позже первого слова.
        vec![
            Act::SpeaksUp,
            Act::Waits(10),
            Act::Frames(1),
            Act::Say(400),
            Act::Record,
        ],
        vec![
            Act::SpeaksUp,
            Act::Waits(40),
            Act::Frames(1),
            Act::Say(400),
            Act::Record,
        ],
        restored(Swap::Nothing),
        restored(Swap::Rewritten),
        restored(Swap::AtTheLastMoment),
        restored(Swap::OnceRestored),
    ]
}

struct Life {
    chain: Vec<Act>,
    finding: Option<(&'static str, String)>,
    lived: law::Lived,
}

/// Мир одной жизни. Половина их — без отсчёта: там говорят с первого же мига. Терпение к диску у каждой третьей настоящее.
fn room_of(seed: u64) -> Room {
    // Свой бросок: иначе одна и та же беда всегда доставалась бы одному и тому же миру.
    let mut dice = Dice::of(!seed);
    let countdown = dice.roll(2) as u32;
    Room::new(countdown, dice.roll(3) == 0)
}

fn run(seed: u64, acts: impl IntoIterator<Item = Act>) -> Life {
    run_in(room_of(seed), acts)
}

fn run_in(mut room: Room, acts: impl IntoIterator<Item = Act>) -> Life {
    let mut chain = Vec::new();
    for act in acts {
        room.act(act);
        chain.push(act);
        if room.is_over() {
            break;
        }
    }
    if !room.is_over() {
        room.settles();
    }
    Life {
        chain,
        finding: room.finding.take(),
        lived: room.lived,
    }
}

/// Каждый известный конец сам по себе, в чистом мире. В случайных жизнях он тоже есть, но то, что было до него, может и увести от беды: поймать её тогда — везение.
#[test]
fn every_known_end_is_reached_for_sure() {
    let all = endings().len() as u64;
    let lived = side_by_side((0..all).collect(), |number| {
        let ending = endings().swap_remove(number as usize);
        run_in(Room::new(0, false), ending)
    });
    let mut full = law::Lived::default();
    lived.iter().for_each(|life| full.adds(life.lived));
    let findings = lived.into_iter().zip(0..).filter_map(|(life, number)| {
        let (kind, words) = life.finding?;
        Some(format!(
            "— конец {number}: {kind}: {words}\n  {:?}",
            life.chain
        ))
    });
    let findings: Vec<_> = findings.collect();
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    assert!(full.is_full(), "проверять было нечего: {full:?}");
}

fn live(seed: u64) -> Life {
    let mut dice = Dice::of(seed);
    let steps = number("FASTICREATOR_SAID_STEPS").map_or(STEPS, |steps| steps as usize);
    let mut acts: Vec<Act> = (0..steps).map(|_| next(&mut dice)).collect();
    let mut endings = endings();
    let ending = endings.swap_remove((seed % endings.len() as u64) as usize);
    acts.extend([Act::DeviceAnswers, Act::DiskAnswers]);
    acts.extend(ending);
    run(seed, acts)
}

#[test]
fn what_was_said_is_in_the_project_or_the_person_knows() {
    let from = number("FASTICREATOR_SAID_FROM").unwrap_or(0);
    let lives = number("FASTICREATOR_SAID_LIVES").unwrap_or(LIVES);
    let seeds: Vec<u64> = (from..from + lives).collect();
    let lived = side_by_side(seeds.clone(), live);
    let mut all = law::Lived::default();
    let mut told: Vec<(&str, String)> = Vec::new();
    for (seed, life) in seeds.into_iter().zip(lived) {
        all.adds(life.lived);
        let Some((kind, words)) = life.finding else {
            continue;
        };
        eprintln!("зерно {seed}: {kind}: {words} {:?}", life.chain);
        // Беду одного рода разбирают один раз.
        if told.iter().any(|(known, _)| *known == kind) {
            continue;
        }
        let (chain, words) = shortest((life.chain, words), |acts| {
            let life = run(seed, acts);
            let same = life.finding.filter(|(own, _)| *own == kind);
            same.map(|(_, words)| (life.chain, words))
        });
        told.push((
            kind,
            format!("— {kind}: {words} (FASTICREATOR_SAID_FROM={seed} FASTICREATOR_SAID_LIVES=1)\n  действия: {chain:?}"),
        ));
    }
    let told: Vec<String> = told.into_iter().map(|(_, told)| told).collect();
    assert!(told.is_empty(), "{}", told.join("\n"));
    // Зелёный ответ чего-то стоит, только если в жизнях говорили. Одной повторяемой это не должно, как и жизни, от которой оставили один конец: записей там не возвращают.
    let is_cut = lives < LIVES || number("FASTICREATOR_SAID_STEPS").is_some();
    assert!(is_cut || all.is_lively(), "проверять было нечего: {all:?}");
    eprintln!("{all:?}");
}
