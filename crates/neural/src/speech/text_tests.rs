//! Правила выбора слогов и задание целиком: от звука до фраз.
use super::{
    Ask, Dictation, Heard, MARK_SECONDS, Phrase, Piece, RATE, SpeechFolders, Transcribe,
    line::Line,
    model_tests::{REFERENCE, RULES, WORDS},
    rules::{self, Chance},
    vocabulary::Vocabulary,
};
use crate::{Neural, Urgency, timing};
use gpu::{Gpu, Validation};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);
const SIZE: u32 = 200;
/// Слоги крошечного словаря.
const HELLO: u32 = 99;
const WORLD: u32 = 100;
const END: u32 = 150;
const RUSSIAN: u32 = 153;
const MARK: u32 = 161;

fn vocabulary() -> Vocabulary {
    Vocabulary::read(WORDS, RULES, SIZE).unwrap()
}

/// Оценки, где заметен только один номер.
fn scores(token: u32) -> Vec<f32> {
    let mut scores = vec![0.0; SIZE as usize];
    scores[token as usize] = 20.0;
    scores
}

/// Диктует строке эти слоги, как если бы их выбрала модель.
fn dictate(line: &mut Line, tokens: &[u32]) -> Option<Heard> {
    let vocabulary = vocabulary();
    // Служебное начало: на третьем слоге модель уже отвечает первым словом.
    for _ in 0..2 {
        assert_eq!(line.accept(&mut scores(RUSSIAN), &vocabulary, None), None);
    }
    let mut answers = tokens.iter().map(|token| {
        let _ = line.next(&vocabulary);
        line.accept(&mut scores(*token), &vocabulary, None)
    });
    answers.find_map(|answer| answer)
}

#[test]
fn a_letter_split_between_syllables_is_put_together() {
    let vocabulary = vocabulary();
    // «П» и «р» лежат в словаре байтами, записанными чужими буквами.
    assert_eq!(vocabulary.text(&[101, 102, 103, 104, 105]), "Привет");
    assert_eq!(vocabulary.text(&[95, 97, 102]), "Пр");
    assert_eq!(vocabulary.text(&[101, 95]), "П\u{fffd}");
    assert_eq!(vocabulary.text(&[HELLO, END, WORLD, MARK]), " hello world");
    assert_eq!(vocabulary.language(RUSSIAN), "ru");
    assert_eq!(vocabulary.language_id("uk"), Some(154));
}

#[test]
fn phrases_come_with_their_places() {
    let mut line = Line::new(None, MARK + 30);
    let heard = dictate(
        &mut line,
        &[
            MARK,
            HELLO,
            MARK + 10,
            MARK + 12,
            WORLD,
            HELLO,
            MARK + 20,
            END,
        ],
    );
    let phrase = |from: u32, to: u32, text: &str| Phrase {
        seconds: from as f32 * MARK_SECONDS..to as f32 * MARK_SECONDS,
        text: text.into(),
        words: Vec::new(),
    };
    let heard = heard.expect("текст дописан");
    assert_eq!(heard.language, "ru");
    assert_eq!(
        heard.phrases,
        [phrase(0, 10, "hello"), phrase(12, 20, "world hello")]
    );
    assert!(!heard.is_doubtful);
}

#[test]
fn marks_go_in_pairs_and_never_back() {
    let vocabulary = vocabulary();
    let allowed = |written: &[u32]| {
        let mut scores = vec![0.0; SIZE as usize];
        rules::forbid(&mut scores, written, &vocabulary, MARK + 30);
        let is_allowed = |token: u32| scores[token as usize].is_finite();
        (
            is_allowed(HELLO),
            is_allowed(END),
            (MARK..SIZE)
                .filter(|mark| is_allowed(*mark))
                .collect::<Vec<_>>(),
        )
    };
    // Начинается с отметки, и не позже конца звука.
    assert_eq!(allowed(&[]), (false, false, (MARK..=MARK + 30).collect()));
    // После открывающей отметки только слова.
    assert_eq!(allowed(&[MARK + 5]), (true, true, vec![]));
    // Фраза не бывает пустой и не идёт назад.
    assert_eq!(
        allowed(&[MARK + 5, HELLO]),
        (true, true, (MARK + 6..=MARK + 30).collect())
    );
    // Закрытая фраза: новая начинается не раньше её конца.
    assert_eq!(
        allowed(&[MARK + 5, HELLO, MARK + 9]),
        (false, true, (MARK + 9..=MARK + 30).collect())
    );
    assert_eq!(
        allowed(&[MARK + 5, HELLO, MARK + 9, MARK + 9]),
        (true, true, vec![])
    );
    // Звук кончился ровно на последней отметке.
    assert_eq!(allowed(&[MARK + 30, HELLO]).2, Vec::<u32>::new());
}

#[test]
fn looping_text_is_tried_again_and_then_marked_doubtful() {
    let vocabulary = vocabulary();
    let mut line = Line::new(Some(RUSSIAN), MARK + 30);
    let mut starts = 0;
    let heard = (0..5000).find_map(|_| {
        let written = line.next(&vocabulary);
        starts += u32::from(written.place == 0);
        let token = if written.place == 2 { MARK } else { HELLO };
        line.accept(&mut scores(token), &vocabulary, None)
    });
    assert_eq!(starts, 6, "по попытке на каждую температуру");
    assert!(heard.expect("попытки кончаются").is_doubtful);
}

#[test]
fn an_honest_repetition_is_not_a_loop() {
    let mut line = Line::new(None, MARK + 30);
    // Одна и та же фраза из десяти слогов, сказанная три раза, и частое «да, да, да».
    let phrase = [HELLO, WORLD, 4, 5, 6, HELLO, HELLO, HELLO, 7, 8];
    let mut tokens = vec![MARK];
    tokens.extend(phrase.repeat(3));
    tokens.extend([MARK + 20, END]);
    let heard = dictate(&mut line, &tokens).expect("текст дописан");
    assert!(!heard.is_doubtful);
    assert_eq!(heard.phrases[0].text.matches("world").count(), 3);
}

#[test]
fn silence_gives_no_text() {
    let vocabulary = vocabulary();
    let mut line = Line::new(Some(RUSSIAN), MARK + 30);
    // Тишина почти наверняка, а слова наугад.
    let _ = line.accept(&mut scores(159), &vocabulary, None);
    let heard = (0..).find_map(|step| {
        let mut flat = vec![0.0; SIZE as usize];
        flat[END as usize] = if step > 5 { 3.0 } else { 0.0 };
        line.accept(&mut flat, &vocabulary, None)
    });
    let heard = heard.unwrap();
    assert_eq!((heard.phrases, heard.is_doubtful), (vec![], false));
}

#[test]
fn an_unsure_language_follows_the_neighbours() {
    let vocabulary = vocabulary();
    let language = |sureness: f32, usual| {
        let mut scores = vec![0.0; SIZE as usize];
        scores[152] = sureness;
        let mut line = Line::new(None, MARK);
        let _ = line.accept(&mut scores, &vocabulary, usual);
        vocabulary.language(line.language().unwrap()).to_owned()
    };
    assert_eq!(language(9.0, Some(RUSSIAN)), "en");
    assert_eq!(language(0.1, Some(RUSSIAN)), "ru");
    assert_eq!(language(0.1, None), "en");
}

#[test]
fn chance_repeats_itself_from_the_same_start() {
    let vocabulary = vocabulary();
    let row = |seed| {
        let mut chance = Chance::new(seed);
        let mut pick = || {
            let mut scores = vec![0.0; SIZE as usize];
            rules::choose(&mut scores, &vocabulary, 1.0, &mut chance).token
        };
        (0..20).map(|_| pick()).collect::<Vec<_>>()
    };
    assert_eq!(row(5), row(5));
    assert_ne!(row(5), row(77));
}

/// Приносит заготовленные куски и складывает ответы.
struct Script {
    pieces: std::vec::IntoIter<Piece<usize>>,
    answers: Sender<(usize, Heard)>,
}

impl Dictation for Script {
    type Mark = usize;

    fn next(&mut self) -> Option<Piece<usize>> {
        self.pieces.next()
    }

    fn heard(&mut self, mark: usize, heard: Heard) {
        // Если тест уже не слушает, ответ никому не нужен.
        let _ = self.answers.send((mark, heard));
    }

    fn progress(&self) -> f32 {
        0.5
    }
}

fn script(sounds: Vec<Vec<f32>>) -> (Script, Receiver<(usize, Heard)>) {
    let pieces: Vec<_> = sounds
        .into_iter()
        .enumerate()
        .map(|(mark, sound)| Piece {
            mark,
            sound,
            ask: Ask::Text { language: None },
        })
        .collect();
    script_of(pieces)
}

fn script_of(pieces: Vec<Piece<usize>>) -> (Script, Receiver<(usize, Heard)>) {
    let (answers, received) = channel();
    let script = Script {
        pieces: pieces.into_iter(),
        answers,
    };
    (script, received)
}

fn folders(text: &Path) -> SpeechFolders {
    SpeechFolders {
        text: text.to_owned(),
        words: None,
    }
}

/// Папка с крошечной моделью; исчезает вместе с тестом.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("fasticreator-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, bytes) in super::FILES.iter().zip([REFERENCE, WORDS, RULES]) {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        let words = folder.join("words");
        std::fs::create_dir_all(&words).unwrap();
        let files = [timing::tests::REFERENCE, timing::tests::LETTERS];
        for (name, bytes) in timing::FILES.iter().zip(files) {
            std::fs::write(words.join(name), bytes).unwrap();
        }
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_piece_is_answered_once_whatever_lane_it_took() {
    let folder = Folder::new("speech");
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    // Кусков больше, чем дорожек; есть пустой и испорченный.
    let tone = |step: usize| {
        let wave = move |sample: usize| (sample as f32 * 0.01 * (step + 1) as f32).sin() * 0.3;
        (0..(step + 1) * RATE as usize / 5)
            .map(wave)
            .collect::<Vec<_>>()
    };
    let mut sounds: Vec<_> = (0..4).map(tone).collect();
    sounds.extend([vec![], vec![f32::NAN; 1000]]);
    let transcribe = |sounds: Vec<Vec<f32>>| {
        let (script, received) = script(sounds);
        let job = Transcribe::new(folders(&folder.0), script);
        let ticket = neural.run(Urgency::Background, job);
        ticket.wait(WAIT).expect("успели").expect("без ошибок");
        drop(ticket);
        let mut answers: Vec<_> = received.try_iter().collect();
        answers.sort_by_key(|(mark, _)| *mark);
        answers
    };
    let together = transcribe(sounds.clone());
    assert_eq!(
        together.iter().map(|(mark, _)| *mark).collect::<Vec<_>>(),
        (0..sounds.len()).collect::<Vec<_>>()
    );
    // Соседние дорожки друг другу не мешают: поодиночке выходит то же самое.
    for (mark, heard) in together.iter().take(3) {
        let alone = transcribe(vec![sounds[*mark].clone()]);
        assert_eq!(alone[0].1.phrases, heard.phrases, "кусок {mark}");
    }
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Готовый текст получает слова без первой сети, а услышанный только что — вместе с ней.
#[test]
fn words_are_found_in_known_and_new_text() {
    let folder = Folder::new("speech-words");
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let sound: Vec<f32> = (0..RATE * 4).map(|at| (at as f32 * 0.05).sin()).collect();
    let phrase = |text: &str, start: f32| Phrase {
        seconds: start..start + 1.0,
        text: text.into(),
        words: Vec::new(),
    };
    let known = Heard {
        hums: Vec::new(),
        language: "ru".into(),
        phrases: vec![phrase("Раз, два.", 0.0), phrase("Три", 2.0)],
        is_doubtful: false,
    };
    let silent = Heard::default();
    let pieces = [known.clone(), silent.clone()].map(Ask::Words);
    let run = |text: PathBuf, asks: Vec<Ask>| {
        let pieces = asks.into_iter().enumerate().map(|(mark, ask)| Piece {
            mark,
            sound: sound.clone(),
            ask,
        });
        let (script, received) = script_of(pieces.collect());
        let folders = SpeechFolders {
            text,
            words: Some(folder.0.join("words")),
        };
        let ticket = neural.run(Urgency::Background, Transcribe::new(folders, script));
        ticket.wait(WAIT).expect("успели").expect("без ошибок");
        received.try_iter().collect::<Vec<_>>()
    };
    let answers = run("/no/such/model".into(), pieces.to_vec());
    assert_eq!(answers[1], (1, silent));
    let heard = &answers[0].1;
    let texts: Vec<_> = heard.phrases.iter().map(|phrase| &phrase.text).collect();
    assert_eq!(texts, ["Раз, два.", "Три"]);
    let counts: Vec<_> = heard.phrases.iter().map(|one| one.words.len()).collect();
    assert_eq!(counts, [2, 1]);
    for phrase in &heard.phrases {
        let (first, last) = (&phrase.words[0], phrase.words.last().unwrap());
        assert_eq!(phrase.seconds, first.seconds.start..last.seconds.end);
    }

    let answers = run(folder.0.clone(), vec![Ask::Text { language: None }]);
    let phrases = &answers[0].1.phrases;
    assert!(!phrases.is_empty(), "крошечная модель промолчала");
    assert!(phrases.iter().any(|phrase| !phrase.words.is_empty()));
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn a_missing_model_is_named_in_the_error() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let neural = Neural::start(gpu, || {}).unwrap();
    let (script, _received) = script(vec![vec![0.0; 100]]);
    let job = Transcribe::new(folders(Path::new("/no/such/model")), script);
    let ticket = neural.run(Urgency::Background, job);
    let error = ticket.wait(WAIT).unwrap().unwrap_err().to_string();
    assert!(
        error.contains("/no/such/model/model.safetensors"),
        "{error}"
    );
}

/// Настоящая модель на настоящей записи: `FASTICREATOR_SPEECH_MODEL` — папка модели,
/// `FASTICREATOR_SPEECH_SOUND` — отсчёты `f32` на 16 кГц без заголовка.
#[test]
#[ignore = "нужны скачанная модель и запись: cargo test -p neural --release -- --ignored --nocapture real_speech"]
fn real_speech() {
    let variable = |name| std::env::var_os(name).expect(name);
    let folder = PathBuf::from(variable("FASTICREATOR_SPEECH_MODEL"));
    let bytes = std::fs::read(variable("FASTICREATOR_SPEECH_SOUND")).unwrap();
    let numbers = bytes.as_chunks::<4>().0.iter();
    let sound: Vec<f32> = numbers.map(|number| f32::from_le_bytes(*number)).collect();
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let neural = Neural::start(gpu, || {}).unwrap();
    let clock = Instant::now();
    let pieces = super::cut(&sound);
    let sounds = pieces.iter().map(|piece| sound[piece.clone()].to_vec());
    let (script, received) = script(sounds.collect());
    let ticket = neural.run(
        Urgency::Background,
        Transcribe::new(folders(&folder), script),
    );
    ticket.wait(WAIT * 5).expect("успели").expect("без ошибок");
    let spent = clock.elapsed().as_secs_f32();
    let mut answers: Vec<_> = received.try_iter().collect();
    answers.sort_by_key(|(mark, _)| *mark);
    for (mark, heard) in answers {
        let start = pieces[mark].start as f32 / RATE as f32;
        println!(
            "[{start:.2}] {} сомнительно: {}",
            heard.language, heard.is_doubtful
        );
        for Phrase { seconds, text, .. } in heard.phrases {
            println!(
                "  {:6.2}–{:6.2} {text}",
                start + seconds.start,
                start + seconds.end
            );
        }
    }
    let length = sound.len() as f32 / RATE as f32;
    println!(
        "{length:.0} с звука за {spent:.1} с: в {:.1} раза быстрее",
        length / spent
    );
}
