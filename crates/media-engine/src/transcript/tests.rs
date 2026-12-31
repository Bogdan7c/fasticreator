//! Путь от файла до текста: участки, сеть, диск.
use super::{shelf::TextFolder, *};
use crate::{SeenFile, error::EngineError, test_support::*};
use neural::{
    Neural,
    speech::{Heard, Phrase},
    timing::Word,
};
use std::{
    ops::Deref,
    sync::atomic::{AtomicBool, Ordering},
    thread::JoinHandle,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);

/// Папка теста, исчезает вместе с ним. Внутри крошечная модель и место для текстов.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("transcript-{name}-{}", std::process::id()));
        if folder.exists() {
            std::fs::remove_dir_all(&folder).unwrap();
        }
        tiny_speech_model(&folder.join("model"));
        tiny_timing_model(&folder.join("words"));
        Self(folder)
    }

    fn listener(&self) -> Listener {
        Listener {
            model: "tiny".into(),
            files: self.0.join("model"),
            words: None,
            shelf: self.0.join("texts"),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Пять минут гула с короткой паузой каждые семь секунд.
fn talk() -> PathBuf {
    media(
        "transcript-talk.wav",
        "-f lavfi -i aevalsrc='0.2*sin(1500*t)*gt(mod(t,7),0.4)':s=16000:d=300 -c:a pcm_s16le",
    )
}

/// Заказывает и сам смотрит, какие файлы лежат на месте.
trait WantsNow {
    fn want_now(&self, listener: Listener, needs: Vec<SpeechNeed>, reach: Reach);
}

impl WantsNow for Hearing {
    fn want_now(&self, listener: Listener, needs: Vec<SpeechNeed>, reach: Reach) {
        let files = needs.iter().map(|need| SeenFile::of(&need.source));
        let files = files.filter_map(Result::ok).collect();
        assert!(self.want(self.turn_now(), listener, (needs, files), reach));
    }
}

fn need(source: PathBuf, start: f64, end: f64, focus: f64) -> SpeechNeed {
    SpeechNeed {
        source,
        start: seconds(start),
        end: seconds(end),
        focus: seconds(focus),
    }
}

/// Слушает в своём потоке всё, что закажет проверка, пока жив сам.
struct Transcriber {
    hearing: Hearing,
    is_over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Deref for Transcriber {
    type Target = Hearing;

    fn deref(&self) -> &Hearing {
        &self.hearing
    }
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        let ended = self.thread.take().unwrap().join();
        // Проверка уже падает: вторая паника при уборке остановила бы весь процесс вместе с остальными проверками.
        if !std::thread::panicking() {
            ended.unwrap();
        }
    }
}

fn transcriber() -> Transcriber {
    let neural = Neural::start(gpu(), || {}).unwrap();
    let hearing = Hearing::default();
    let is_over = Arc::<AtomicBool>::default();
    let (own, ends) = (hearing.clone(), Arc::clone(&is_over));
    let listens = move || {
        let network = || Ok(neural.clone());
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|write| {
                write();
                true
            },
        };
        while !ends.load(Ordering::Acquire) {
            own.listen(own.turn_now(), &means, &mut |sign| {
                assert!(
                    sign.is_alive && (0.0..=1.0).contains(&sign.share),
                    "{sign:?}"
                );
                !ends.load(Ordering::Acquire)
            });
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    Transcriber {
        hearing,
        is_over,
        thread: Some(std::thread::spawn(listens)),
    }
}

/// Ждёт, пока заказ не закончится.
fn wait(transcriber: &Transcriber) -> SpeechProgress {
    let start = Instant::now();
    loop {
        match transcriber.progress().expect("заказ есть") {
            SpeechProgress::Working(share) => assert!(start.elapsed() < WAIT, "{share}"),
            done => return done,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Готовый текст, который ни с чем не спутать.
fn known(text: &str, start: f64) -> Spoken {
    Spoken {
        start: seconds(start),
        end: seconds(start + 1.0),
        text: text.into(),
        language: "ru".into(),
        is_doubtful: false,
        words: None,
        hums: None,
    }
}

#[test]
fn sections_meet_in_pauses_without_gaps() {
    let source = talk();
    let mut end = 0.0;
    let mut heard = 0.0;
    for number in 0..4 {
        for piece in Section(number).read(&source, &mut || true).unwrap() {
            let start = piece.start.as_secs_f64();
            let length = piece.sound.len() as f64 / f64::from(neural::speech::RATE);
            // Кусок пропускает разве что полную тишину перед собой.
            assert!(
                (-0.001..0.5).contains(&(start - end)),
                "после {end} сразу {start}"
            );
            if start > 0.0 {
                assert!(
                    start % 7.0 < 0.5 || start % 7.0 > 6.99,
                    "разрез посреди звука: {start}"
                );
            }
            assert!(length <= 28.0);
            end = start + length;
            heard += length;
        }
    }
    assert!((299.9..=300.1).contains(&end), "{end}");
    assert!(heard > 290.0);
}

/// Участок с медленного диска читают не одну секунду, и бросить его можно посередине.
#[test]
fn reading_a_section_can_be_given_up() {
    let mut portions = 0;
    let read = Section(0).read(&talk(), &mut || {
        portions += 1;
        portions < 3
    });
    assert_eq!(read.map(|_| ()), Err(EngineError::Cancelled));
    assert_eq!(portions, 3);
}

#[test]
fn sections_go_from_the_cursor_outwards() {
    let numbers = |start, end, focus| {
        let sections = Section::between(
            MediaRange::new(seconds(start), seconds(end)),
            seconds(focus),
        );
        sections.iter().map(|section| section.0).collect::<Vec<_>>()
    };
    assert_eq!(numbers(0.0, 500.0, 250.0), [2, 1, 3, 0, 4]);
    // У самой границы нужен и сосед: она могла сдвинуться.
    assert_eq!(numbers(125.0, 130.0, 126.0), [1, 0]);
    assert_eq!(numbers(140.0, 200.0, 0.0), [1]);
}

#[test]
fn a_heard_file_is_never_heard_again() {
    let folder = Folder::new("again");
    let source = talk();
    let order = vec![need(source.clone(), 0.0, 60.0, 0.0)];
    let first = transcriber();
    first.want_now(folder.listener(), order.clone(), Reach::Everything);
    assert_eq!(wait(&first), SpeechProgress::Ready);
    let heard: Vec<_> = first.transcripts().of(&source).cloned().collect();
    drop(first);
    // Модели больше нет: всё, что нужно, уже лежит на диске.
    std::fs::remove_dir_all(folder.0.join("model")).unwrap();
    let second = transcriber();
    second.want_now(folder.listener(), order, Reach::Everything);
    assert_eq!(wait(&second), SpeechProgress::Ready);
    let known: Vec<_> = second.transcripts().of(&source).cloned().collect();
    assert_eq!(known, heard);
}

#[test]
fn ready_text_comes_in_order_and_other_models_do_not_mix_in() {
    let folder = Folder::new("order");
    let source = talk();
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    shelf
        .write(Section(0), &[known("раз", 1.0), known("два", 100.0)])
        .unwrap();
    shelf.write(Section(1), &[known("три", 130.0)]).unwrap();
    let transcriber = transcriber();
    // Курсор во втором участке, а текст всё равно идёт по порядку.
    transcriber.want_now(
        folder.listener(),
        vec![need(source.clone(), 0.0, 200.0, 190.0)],
        Reach::Everything,
    );
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    let transcripts = transcriber.transcripts();
    let texts: Vec<_> = transcripts.of(&source).map(|spoken| &spoken.text).collect();
    assert_eq!(texts, ["раз", "два", "три"]);
    assert_eq!(transcripts.of(Path::new("other.wav")).count(), 0);
    // Файлов другой модели нет, и тексты прежней за её ответ не выдаются.
    let other = Listener {
        model: "other".into(),
        files: folder.0.join("missing"),
        ..folder.listener()
    };
    transcriber.want_now(
        other,
        vec![need(source.clone(), 0.0, 60.0, 0.0)],
        Reach::Everything,
    );
    assert!(matches!(
        wait(&transcriber),
        SpeechProgress::Failed(EngineError::Neural(_))
    ));
    assert_eq!(transcriber.transcripts().of(&source).count(), 0);
    // Прежняя модель после этого снова в деле.
    transcriber.want_now(
        folder.listener(),
        vec![need(source.clone(), 0.0, 200.0, 0.0)],
        Reach::Everything,
    );
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    assert_eq!(transcriber.transcripts().of(&source).count(), 3);
}

#[test]
fn a_missing_file_does_not_stop_the_others() {
    let folder = Folder::new("missing");
    let source = talk();
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    shelf.write(Section(0), &[known("раз", 1.0)]).unwrap();
    let transcriber = transcriber();
    let needs = vec![
        need("/no/such/file.wav".into(), 0.0, 10.0, 0.0),
        need(source.clone(), 0.0, 60.0, 0.0),
    ];
    transcriber.want_now(folder.listener(), needs, Reach::Everything);
    assert!(matches!(wait(&transcriber), SpeechProgress::Failed(_)));
    let start = Instant::now();
    while transcriber.transcripts().of(&source).count() == 0 {
        assert!(start.elapsed() < WAIT);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn stopping_forgets_the_order() {
    let folder = Folder::new("stop");
    let transcriber = transcriber();
    assert_eq!(transcriber.progress(), None);
    transcriber.want_now(
        folder.listener(),
        vec![need(talk(), 0.0, 300.0, 0.0)],
        Reach::Everything,
    );
    transcriber.stop();
    assert_eq!(transcriber.progress(), None);
    // Закрытие не ждёт, пока сеть дослушает пять минут.
    let start = Instant::now();
    drop(transcriber);
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn silence_needs_no_network() {
    let folder = Folder::new("silence");
    std::fs::remove_dir_all(folder.0.join("model")).unwrap();
    let source = media(
        "transcript-silence.wav",
        "-f lavfi -i anullsrc=r=16000:cl=mono -t 5 -c:a pcm_s16le",
    );
    let transcriber = transcriber();
    transcriber.want_now(
        folder.listener(),
        vec![need(source.clone(), 0.0, 5.0, 0.0)],
        Reach::Everything,
    );
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    assert_eq!(transcriber.transcripts().of(&source).count(), 0);
}

/// Вернулись — значит, узнали всё, что можно. Готовому тексту с диска нейросеть не нужна, а без неё неуслышанное честно названо неудачей.
#[test]
fn listening_returns_when_everything_is_known() {
    let folder = Folder::new("returns");
    let source = talk();
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    shelf.write(Section(0), &[known("раз", 1.0)]).unwrap();
    let hearing = Hearing::default();
    let network = || Err(EngineError::Neural("видеокарты нет".into()));
    let means = ListeningMeans {
        network: &network,
        on_shelf: &|write| {
            write();
            true
        },
    };
    let mut go_on = |_| true;
    hearing.listen(hearing.turn_now(), &means, &mut go_on);
    assert_eq!(hearing.progress(), None, "ничего и не просили");
    let needs = |end| vec![need(source.clone(), 0.0, end, 0.0)];
    hearing.want_now(folder.listener(), needs(60.0), Reach::Everything);
    hearing.listen(hearing.turn_now(), &means, &mut go_on);
    assert_eq!(hearing.progress(), Some(SpeechProgress::Ready));
    hearing.want_now(folder.listener(), needs(200.0), Reach::Everything);
    hearing.listen(hearing.turn_now(), &means, &mut go_on);
    assert!(matches!(
        hearing.progress(),
        Some(SpeechProgress::Failed(_))
    ));
    assert_eq!(hearing.transcripts().of(&source).count(), 1);
}

/// Без просьбы слушать берётся только готовое, а сеть и звук не трогаются. Остановка на полпути
/// оставляет то, что уже услышано.
#[test]
fn stored_text_is_shown_without_listening() {
    let folder = Folder::new("stored");
    let source = talk();
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    shelf.write(Section(0), &[known("раз", 1.0)]).unwrap();
    let transcriber = transcriber();
    let needs = |end| vec![need(source.clone(), 0.0, end, 0.0)];
    let count = || transcriber.transcripts().of(&source).count();
    transcriber.want_now(folder.listener(), needs(200.0), Reach::Stored);
    assert_eq!(wait(&transcriber), SpeechProgress::Missing);
    assert_eq!(count(), 1);
    transcriber.want_now(folder.listener(), needs(60.0), Reach::Stored);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    // Теперь слушать разрешили: недостающий участок появляется.
    transcriber.want_now(folder.listener(), needs(200.0), Reach::Everything);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    transcriber.want_now(folder.listener(), needs(300.0), Reach::Everything);
    transcriber.want_now(folder.listener(), needs(300.0), Reach::Stored);
    assert_eq!(wait(&transcriber), SpeechProgress::Missing);
    assert!(count() >= 1);
    transcriber.want_now(folder.listener(), Vec::new(), Reach::Everything);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
}

/// Модель слов появилась позже текста: текст остаётся прежним и на виду, речь заново не
/// слушается, а найденные слова ложатся на диск.
#[test]
fn words_are_added_to_a_ready_text() {
    let folder = Folder::new("words");
    let source = talk();
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    let texts = [known("раз два", 1.0), known("три", 100.0)];
    shelf.write(Section(0), &texts).unwrap();
    std::fs::remove_dir_all(folder.0.join("model")).unwrap();
    let transcriber = transcriber();
    let order = vec![need(source.clone(), 0.0, 60.0, 0.0)];
    transcriber.want_now(folder.listener(), order.clone(), Reach::Everything);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    let with_words = Listener {
        words: Some(folder.0.join("words")),
        ..folder.listener()
    };
    // Одного просмотра для поиска мало.
    transcriber.want_now(with_words.clone(), order.clone(), Reach::Stored);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    let spoken = |transcripts: Transcripts| transcripts.of(&source).cloned().collect::<Vec<_>>();
    assert_eq!(spoken(transcriber.transcripts()), texts);
    transcriber.want_now(with_words.clone(), order.clone(), Reach::Everything);
    assert_eq!(transcriber.transcripts().of(&source).count(), 2);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
    let found = spoken(transcriber.transcripts());
    let words: Vec<Vec<_>> = found
        .iter()
        .map(|spoken| {
            let words = spoken.words.iter().flatten();
            words.map(|word| &spoken.text[word.text.clone()]).collect()
        })
        .collect();
    assert_eq!(words, [vec!["раз", "два"], vec!["три"]]);
    assert!(transcriber.transcripts().knows_hums());
    let mut last = MediaTime::ZERO;
    for word in found
        .iter()
        .flat_map(|spoken| spoken.words.iter().flatten())
    {
        assert!(word.start >= last && word.end > word.start);
        last = word.end;
    }
    drop(transcriber);
    // Текст прежней версии: слова известны, а запинок ещё не искали. Их ищут тем же проходом.
    let file = shelf.path(Section(0));
    let mut old: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for phrase in old.as_array_mut().unwrap() {
        phrase.as_object_mut().unwrap().remove("hums").unwrap();
    }
    std::fs::write(&file, old.to_string()).unwrap();
    let upgraded = self::transcriber();
    upgraded.want_now(with_words.clone(), order.clone(), Reach::Stored);
    assert_eq!(wait(&upgraded), SpeechProgress::Ready);
    assert!(!upgraded.transcripts().knows_hums());
    upgraded.want_now(with_words.clone(), order.clone(), Reach::Everything);
    assert_eq!(wait(&upgraded), SpeechProgress::Ready);
    assert_eq!(spoken(upgraded.transcripts()), found);
    drop(upgraded);
    // Второй раз модель не нужна.
    std::fs::remove_dir_all(folder.0.join("words")).unwrap();
    let again = self::transcriber();
    again.want_now(with_words, order, Reach::Everything);
    assert_eq!(wait(&again), SpeechProgress::Ready);
    assert_eq!(spoken(again.transcripts()), found);
}

/// Редактор закрыли в тот миг, когда текст появился: на диск он всё равно попадает.
#[test]
fn closing_at_once_keeps_the_heard_text() {
    let folder = Folder::new("closing");
    let source = talk();
    let transcriber = transcriber();
    let order = vec![need(source.clone(), 0.0, 60.0, 0.0)];
    transcriber.want_now(folder.listener(), order, Reach::Everything);
    let start = Instant::now();
    // Без сна между проверками: пауза дала бы работнику время записать текст.
    while transcriber.progress() != Some(SpeechProgress::Ready) {
        assert!(start.elapsed() < WAIT);
        std::hint::spin_loop();
    }
    drop(transcriber);
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    assert!(shelf.read(Section(0)).is_some());
}

/// Тот же заказ после неудачи — это просьба попробовать ещё раз.
#[test]
fn the_same_order_tries_again_after_a_failure() {
    let folder = Folder::new("retry");
    let (model, away) = (folder.0.join("model"), folder.0.join("away"));
    std::fs::rename(&model, &away).unwrap();
    let transcriber = transcriber();
    let order = vec![need(talk(), 0.0, 60.0, 0.0)];
    transcriber.want_now(folder.listener(), order.clone(), Reach::Everything);
    assert!(matches!(wait(&transcriber), SpeechProgress::Failed(_)));
    std::fs::rename(&away, &model).unwrap();
    transcriber.want_now(folder.listener(), order, Reach::Everything);
    assert_eq!(wait(&transcriber), SpeechProgress::Ready);
}

#[test]
fn only_phrases_of_the_range_are_found() {
    let source = PathBuf::from("talk.wav");
    let spoken = [1.0, 119.5, 121.0, 500.0].map(|start| known(&start.to_string(), start));
    let transcripts = Transcripts::from_iter([(source.clone(), spoken.to_vec())]);
    let found = |start, end| {
        let range = MediaRange::new(seconds(start), seconds(end));
        let spoken = transcripts.between(&source, range);
        spoken.map(|spoken| spoken.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(found(0.0, 600.0), ["1", "119.5", "121", "500"]);
    assert_eq!(found(120.0, 122.0), ["119.5", "121"]);
    assert_eq!(found(2.0, 119.5), [""; 0]);
    assert!(transcripts.is_same(&transcripts.clone()));
}

/// Запинка достаётся фразе, после слова которой прозвучала.
#[test]
fn a_hum_belongs_to_the_phrase_before_it() {
    let phrase = |start: f32, text: &str| Phrase {
        seconds: start..start + 1.0,
        text: text.into(),
        words: vec![Word {
            seconds: start..start + 1.0,
            text: 0..text.len(),
        }],
    };
    let heard = Heard {
        phrases: vec![phrase(0.0, "раз"), phrase(3.0, "два")],
        hums: vec![1.5..2.0, 2.2..2.6, 4.5..5.0],
        ..Heard::default()
    };
    let hums: Vec<Vec<_>> = super::worker::from_heard(heard, seconds(10.0))
        .into_iter()
        .map(|spoken| {
            let hums = spoken.hums.unwrap().into_iter();
            hums.map(|hum| (hum.start.as_secs_f64() * 10.0).round())
                .collect()
        })
        .collect();
    assert_eq!(hums, [vec![115.0, 122.0], vec![145.0]]);
}

/// Пять секунд тишины: её ответы ложатся на диск так же, а сеть не нужна.
fn silence() -> PathBuf {
    media(
        "transcript-silence.wav",
        "-f lavfi -i anullsrc=r=16000:cl=mono -t 5 -c:a pcm_s16le",
    )
}

fn writes(write: &mut dyn FnMut()) -> bool {
    write();
    true
}

fn without_network(on_shelf: &dyn Fn(&mut dyn FnMut()) -> bool) -> ListeningMeans<'_> {
    ListeningMeans {
        network: &|| Err(EngineError::Neural("видеокарты нет".into())),
        on_shelf,
    }
}

/// Запись заменили, пока её читали. Прочитанное — не о новой: готовым это не зовут, и на диске о новой ничего нет.
#[test]
fn a_file_replaced_while_it_is_read_is_not_known() {
    let folder = Folder::new("replaced");
    let source = folder.0.join("talk.wav");
    std::fs::copy(silence(), &source).unwrap();
    let hearing = Hearing::default();
    let order = vec![need(source.clone(), 0.0, 5.0, 0.0)];
    hearing.want_now(folder.listener(), order, Reach::Everything);
    let mut looks = 0;
    hearing.listen(hearing.turn_now(), &without_network(&writes), &mut |_| {
        looks += 1;
        // Сначала спрашивают, начинать ли, а дальше — уже посреди чтения.
        if looks == 2 {
            replace_file(&source, &talk());
        }
        true
    });
    assert!(looks > 1);
    let changed = EngineError::SourceChanged(source.clone());
    assert_eq!(hearing.progress(), Some(SpeechProgress::Failed(changed)));
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    assert_eq!(shelf.read(Section(0)), None);
}

/// Просят о том же, а файл под прежним именем уже другой. Прежний текст забыт, и слушают заново.
#[test]
fn a_replaced_file_is_heard_again() {
    let folder = Folder::new("another");
    let source = folder.0.join("talk.wav");
    std::fs::copy(talk(), &source).unwrap();
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    shelf.write(Section(0), &[known("раз", 1.0)]).unwrap();
    let hearing = Hearing::default();
    let order = || vec![need(source.clone(), 0.0, 5.0, 0.0)];
    hearing.want_now(folder.listener(), order(), Reach::Everything);
    let means = without_network(&writes);
    hearing.listen(hearing.turn_now(), &means, &mut |_| true);
    assert_eq!(hearing.transcripts().of(&source).count(), 1);

    replace_file(&source, &silence());
    hearing.want_now(folder.listener(), order(), Reach::Everything);
    assert_eq!(hearing.transcripts().of(&source).count(), 0);
    assert_eq!(hearing.progress(), Some(SpeechProgress::Working(0.0)));
    hearing.listen(hearing.turn_now(), &means, &mut |_| true);
    assert_eq!(hearing.progress(), Some(SpeechProgress::Ready));
}

/// Полку очищают, а ждать её перестали. Расслышанное не пропало: готовым его ещё не зовут, а следующий слушатель запишет.
#[test]
fn a_text_refused_by_the_shelf_is_written_next_time() {
    let folder = Folder::new("refused");
    let source = folder.0.join("talk.wav");
    std::fs::copy(silence(), &source).unwrap();
    let hearing = Hearing::default();
    let order = vec![need(source.clone(), 0.0, 5.0, 0.0)];
    hearing.want_now(folder.listener(), order, Reach::Everything);
    let is_over = std::cell::Cell::new(false);
    let busy = |_: &mut dyn FnMut()| {
        is_over.set(true);
        false
    };
    hearing.listen(hearing.turn_now(), &without_network(&busy), &mut |_| {
        !is_over.get()
    });
    assert!(matches!(
        hearing.progress(),
        Some(SpeechProgress::Working(_))
    ));
    hearing.listen(hearing.turn_now(), &without_network(&writes), &mut |_| true);
    assert_eq!(hearing.progress(), Some(SpeechProgress::Ready));
    let shelf = TextFolder::of(&source, &folder.listener()).unwrap();
    assert_eq!(shelf.read(Section(0)), Some(Vec::new()));
}
