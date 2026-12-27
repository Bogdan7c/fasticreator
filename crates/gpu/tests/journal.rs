//! Что видеокарта рассказывает общему журналу. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
#[path = "../../trace/tests/table/mod.rs"]
mod table;

use common::{Toil, WAIT, open};
use gpu::*;
use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use table::{Table, Told};
use trace::{
    FrameId, FrameTrace, Id, JobId, Label, Level, Limits, Number, Phase, PlanId, Record, Recorder,
    Snapshot, Subsystem,
};

/// Работа, которую ни с какой заминкой не спутать, даже если считает процессор.
const LONG: u32 = 400_000;
const SHORT: u32 = 2_000;
/// На сколько наносекунд расходятся разные переводы одного мгновения с часов видеокарты.
const SLACK: i64 = 1_000_000;

/// Журнал один, а проверок несколько: каждая пишет в него одна.
fn journal(level: Level) -> (MutexGuard<'static, ()>, &'static Recorder) {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let recorder = trace::installed().unwrap_or_else(|| {
        let records_per_thread = NonZeroUsize::new(4096).unwrap();
        let recorder = Recorder::new(Limits {
            memory_bytes: Limits::memory_for(16, records_per_thread),
            records_per_thread,
        });
        trace::install(recorder.unwrap()).unwrap();
        trace::installed().unwrap()
    });
    recorder.set_every_level(level);
    (alone, recorder)
}

/// Всё записанное до сих пор. Каждая запись обязана быть такой, какой её обещает документ.
fn everything(recorder: &Recorder) -> Snapshot {
    let snapshot = recorder.last(Duration::from_secs(600));
    let table = Table::read();
    for record in snapshot.records() {
        let names = record.label.value_names().iter();
        let values = names.filter_map(|name| Some((*name, record.value(name)?.unit)));
        table.check(&Told {
            name: record.label.name(),
            phase: record.phase,
            values: values.collect(),
            about: record.subjects().collect(),
            causes: record.causes().collect(),
        });
    }
    snapshot
}

fn records_of(snapshot: &Snapshot, label: &'static Label, about: impl Into<Id>) -> Vec<Record> {
    let about = about.into();
    let records = snapshot.records();
    records
        .filter(|record| record.is(label) && record.is_about(about))
        .collect()
}

/// Начала и концы отрезков на часах процессора, в наносекундах.
fn stretches(snapshot: &Snapshot, label: &'static Label, about: impl Into<Id>) -> Vec<(i64, i64)> {
    let records = records_of(snapshot, label, about);
    let at = |record: &Record| {
        let known = snapshot.on_processor(record.at);
        known.expect("часы сверены").moment.nanoseconds()
    };
    let (pairs, []) = records.as_chunks::<2>() else {
        panic!("{label:?}: {records:?}");
    };
    let pairs = pairs.iter().map(|[begin, end]| {
        assert_eq!((begin.phase, end.phase), (Phase::Begin, Phase::End));
        (at(begin), at(end))
    });
    pairs.collect()
}

/// Единственный отрезок с такой меткой.
fn stretch(snapshot: &Snapshot, label: &'static Label, about: impl Into<Id>) -> (i64, i64) {
    let found = stretches(snapshot, label, about);
    let [only] = found[..] else {
        panic!("{label:?}: {found:?}");
    };
    only
}

fn length((begin, end): (i64, i64)) -> i64 {
    end - begin
}

fn whole(record: &Record, name: &str) -> i64 {
    match record.value(name).expect("число названо").number {
        Number::Whole(number) => number,
        Number::Real(_) => panic!("здесь только целые"),
    }
}

/// Один проход в полосе кадра.
fn pass(gpu: &Gpu, toil: &Toil, rounds: u32, label: Option<&str>) -> Submission {
    let mut work = gpu.recorder().unwrap();
    let span = label.map(|label| work.begin_span(label));
    toil.record(rounds, |pass| work.dispatch(pass));
    span.into_iter().for_each(|span| work.end_span(span));
    work.submit().unwrap()
}

/// От кадра до его проходов: отправка названа вместе с полосой, ожидание в очереди показывает, за кем стояли, проход
/// длится столько, сколько сказала видеокарта, и всё это на одной шкале с процессором.
#[test]
fn a_frame_is_followed_from_the_submission_to_its_passes() {
    let (_alone, recorder) = journal(Level::Telemetry);
    let card = open();
    let toil = Toil::new(&card);
    let feed = card.watch_timings(TimingFeed::USUAL_DEPTH);
    let trace = FrameTrace::ordered(Some(PlanId::fresh()));
    let frame = card.working_for(trace);
    assert_eq!(frame.purpose(), trace);
    assert_eq!(
        card.purpose(),
        FrameTrace::UNKNOWN,
        "соседняя копия о кадре не знает"
    );

    let stranger = pass(&card, &toil, LONG, Some("чужая работа"));
    let mine = pass(&frame, &toil, LONG, Some("проход кадра"));
    frame.wait(mine, WAIT).unwrap();
    let snapshot = everything(recorder);
    assert_eq!(snapshot.losses, []);
    let [stranger, mine] = [stranger, mine].map(|one| card.numbered(one));

    let sent = records_of(&snapshot, &journal::SUBMIT, mine);
    assert_eq!(sent.len(), 2, "начало и конец");
    assert!(sent[0].is_about(trace.work.unwrap()));
    let causes: Vec<Id> = sent[0].causes().collect();
    assert_eq!(causes, [trace.frame.unwrap().into()]);
    assert_eq!(whole(&sent[0], "lane"), 1, "полоса кадра");

    let queued = records_of(&snapshot, &journal::QUEUED, mine);
    let ahead: Vec<Id> = queued[0].causes().collect();
    assert_eq!(ahead, [stranger.into()]);
    let waited = stretch(&snapshot, &journal::QUEUED, mine);
    let before = stretch(&snapshot, &journal::PASS, stranger);
    let own = stretch(&snapshot, &journal::PASS, mine);
    assert!(
        waited.1 + SLACK >= before.1,
        "ждала конца чужой: {waited:?} {before:?}"
    );
    // Занятый процессор, который изображает видеокарту, медлит и между отметками, но короче самого прохода.
    let before_the_pass = own.0 - waited.1;
    assert!(
        (0..length(own)).contains(&before_the_pass),
        "{waited:?} {own:?}"
    );

    // Журнал и подписчик говорят об одном и том же проходе.
    let timings = feed.take().timings;
    let known = timings
        .iter()
        .find(|one| card.numbered(one.submission) == mine);
    let known = &known.unwrap().spans[0];
    let lasted = length(own) as f64 / 1e6;
    assert!(
        (lasted - known.milliseconds).abs() < 0.1,
        "{lasted} и {known:?}"
    );
    let number = whole(&records_of(&snapshot, &journal::PASS, mine)[0], "pass");
    let names = journal::pass_names();
    let name = names.iter().find(|name| name.pass == number).unwrap();
    assert_eq!(name.content, "проход кадра");

    let finished = records_of(&snapshot, &journal::FINISHED, mine);
    let at = snapshot.on_processor(finished[0].at).unwrap();
    let after = at.moment.nanoseconds() - own.1;
    assert!(
        (0..length(own)).contains(&after),
        "кроме прохода, там ничего нет: {after}"
    );
    // Процессор ждал эту отправку, и ожидание названо её именем.
    let waits = snapshot
        .records()
        .filter(|record| record.is(&journal::WAIT));
    let mut waits = waits.filter(|record| record.causes().eq([Id::from(mine)]));
    assert!(waits.next().unwrap().is_about(trace.work.unwrap()));
}

/// Работа без подписи о себе ничего не говорит, но место в очереди за ней видно всё равно. Не прячет она и того, кто
/// стоял перед ней.
#[test]
fn work_without_a_name_is_still_named_as_the_one_ahead() {
    let (_alone, recorder) = journal(Level::Telemetry);
    let card = open();
    let toil = Toil::new(&card);
    let named = pass(&card, &toil, LONG, Some("долгая"));
    let silent = pass(&card, &toil, LONG, None);
    let mine = pass(&card, &toil, SHORT, Some("за ними"));
    card.wait(mine, WAIT).unwrap();
    let snapshot = everything(recorder);
    let queued = records_of(&snapshot, &journal::QUEUED, card.numbered(mine));
    let ahead: Vec<Id> = queued[0].causes().collect();
    assert_eq!(ahead, [silent, named].map(|one| card.numbered(one).into()));
    let finished = records_of(&snapshot, &journal::FINISHED, card.numbered(silent));
    assert_eq!(
        whole(&finished[0], "known_by"),
        2,
        "конец заметил процессор"
    );
}

/// Одна отправка, в которой подписана только короткая часть. Чужой на время отправки уже отдыхает.
fn partly_named(gpu: &Gpu, toil: &Toil, order: [(u32, Option<&str>); 2]) -> Submission {
    gpu.wait_idle(WAIT).unwrap();
    let mut work = gpu.recorder().unwrap();
    for (rounds, label) in order {
        let span = label.map(|label| work.begin_span(label));
        toil.record(rounds, |pass| work.dispatch(pass));
        span.into_iter().for_each(|span| work.end_span(span));
    }
    work.submit().unwrap()
}

/// Подписывают не всё, что считает видеокарта. Работа без подписи остаётся работой своей отправки: она не выдаётся за
/// очередь к занятой видеокарте, не пропадает, а конец отправки — это её конец, а не конец последней подписи.
#[test]
fn work_without_a_name_next_to_a_named_pass_is_neither_a_queue_nor_nothing() {
    let (_alone, recorder) = journal(Level::Telemetry);
    let card = open();
    let toil = Toil::new(&card);
    let feed = card.watch_timings(TimingFeed::USUAL_DEPTH);
    for order in [
        [(SHORT, Some("короткий")), (LONG, None)],
        [(LONG, None), (SHORT, Some("короткий"))],
    ] {
        let sent = partly_named(&card, &toil, order);
        card.wait(sent, WAIT).unwrap();
        let snapshot = everything(recorder);
        let mine = card.numbered(sent);
        let named = stretch(&snapshot, &journal::PASS, mine);
        // Занятая машина медлит и между отметками: дело здесь — самый длинный из безымянных отрезков.
        let unnamed = stretches(&snapshot, &journal::UNNAMED, mine);
        let unnamed = unnamed.into_iter().max_by_key(|one| length(*one)).unwrap();
        assert!(
            length(unnamed) > length(named),
            "{order:?}: {unnamed:?} и {named:?}"
        );
        let is_named_first = order[0].1.is_some();
        assert_eq!(unnamed.0 >= named.1, is_named_first, "{order:?}");

        let finished = records_of(&snapshot, &journal::FINISHED, mine);
        assert_eq!(whole(&finished[0], "known_by"), 1);
        let at = snapshot.on_processor(finished[0].at).unwrap().moment;
        let after = at.nanoseconds() - named.1.max(unnamed.1);
        assert!((0..length(unnamed)).contains(&after), "{order:?}: {after}");
        // Подписчик узнаёт тот же конец: по нему судят, успел ли кадр.
        let timings = feed.take().timings;
        let timing = timings.iter().find(|one| one.submission == sent).unwrap();
        let end = recorder.moment(timing.finished().unwrap().at);
        let apart = end.nanoseconds() - at.nanoseconds();
        assert!(apart.abs() < SLACK, "{apart}");

        // Стоять ей было не за кем. Видеокарта вправе взяться за неё не мгновенно, но это не вся её работа.
        let queued = records_of(&snapshot, &journal::QUEUED, mine);
        if !queued.is_empty() {
            assert_eq!(queued[0].causes().count(), 0);
            let queued = stretch(&snapshot, &journal::QUEUED, mine);
            assert!(length(queued) < length(unnamed), "{order:?}: {queued:?}");
        }
    }
}

/// Проход, который начали и не закончили, посчитан: молчание о нём выглядело бы как «его не было».
#[test]
fn passes_without_an_end_are_counted_as_unmeasured() {
    let (_alone, recorder) = journal(Level::Telemetry);
    let card = open();
    let toil = Toil::new(&card);
    let mut work = card.recorder().unwrap();
    let span = work.begin_span("законченный");
    toil.record(SHORT, |pass| work.dispatch(pass));
    work.end_span(span);
    for label in ["брошенный", "и этот"] {
        let _ = work.begin_span(label);
    }
    let sent = work.submit().unwrap();
    card.wait(sent, WAIT).unwrap();
    let snapshot = everything(recorder);
    let mine = card.numbered(sent);
    let told = records_of(&snapshot, &journal::UNMEASURED, mine);
    let told: Vec<i64> = told.iter().map(|one| whole(one, "passes")).collect();
    assert_eq!(told, [2]);
    let passes = records_of(&snapshot, &journal::PASS, mine);
    assert_eq!(passes.len(), 2, "начало и конец измеренного");
}

/// Полосы и видеокарты считают отправки каждая со своей единицы, а в журнале их не спутать.
#[test]
fn submissions_of_different_lanes_and_cards_have_different_numbers() {
    let (_alone, _) = journal(Level::Off);
    let cards = [open(), open()];
    let mut numbers = Vec::new();
    for card in &cards {
        let picture = card.recorder().unwrap().submit().unwrap();
        let background = card.computation().unwrap().submit().unwrap();
        let sound = card.sound_computation().unwrap().submit().unwrap();
        numbers.extend([picture, background, sound].map(|one| card.numbered(one)));
    }
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 6);
}

/// Пока подробности не просили, видеокарта ничего не меряет и не пишет ни слова.
#[test]
fn nothing_is_measured_until_it_is_asked_for() {
    let (_alone, recorder) = journal(Level::Events);
    let card = open();
    let toil = Toil::new(&card);
    let written = recorder.status().written;
    let sent = pass(&card, &toil, SHORT, Some("никому не нужный проход"));
    card.wait(sent, WAIT).unwrap();
    assert_eq!(recorder.status().written, written);
    let names = journal::pass_names();
    let is_mine = |name: &journal::PassName| name.content == "никому не нужный проход";
    assert!(!names.iter().any(is_mine));

    // Звук и на уровне телеметрии не меряется: чтение отметок задержало бы его поток.
    recorder.set_every_level(Level::Telemetry);
    let mut work = card.sound_computation().unwrap();
    let span = work.begin_span("звук");
    toil.record(SHORT, |pass| work.dispatch(pass));
    work.end_span(span);
    let sound = work.submit().unwrap();
    card.wait(sound, WAIT).unwrap();
    let snapshot = everything(recorder);
    let sound = card.numbered(sound);
    assert_eq!(records_of(&snapshot, &journal::SUBMIT, sound).len(), 2);
    assert!(records_of(&snapshot, &journal::SOUND_PASS, sound).is_empty());
}

/// Сколько байтов перевезла отправка и сколько собирался шейдер, видно под номером кадра.
#[test]
fn copies_and_shaders_are_charged_to_the_work() {
    let (_alone, recorder) = journal(Level::Telemetry);
    let card = open();
    let work = JobId::fresh();
    let frame = card.working_for(FrameTrace::ordered(None).inside(work));
    let _toil = Toil::new(&frame);
    let bytes = [7u8; 64 * 4];
    frame
        .upload_texture(Purpose::Source, Size::new(16, 4), Format::Rgba8, &bytes, 64)
        .unwrap();
    frame.wait_idle(WAIT).unwrap();
    let snapshot = everything(recorder);
    assert_eq!(records_of(&snapshot, &journal::PIPELINE, work).len(), 2);
    let submitted = records_of(&snapshot, &journal::SUBMIT, work);
    let mut sent = submitted[0].subjects();
    let submission = sent.find(|id| matches!(id, Id::Submission(_))).unwrap();
    let copied = records_of(&snapshot, &journal::COPIED, submission);
    let moved = ["to_card", "from_card", "within_card"].map(|name| whole(&copied[0], name));
    assert_eq!(
        moved,
        [0, 0, 256],
        "процессор положил пиксели раньше, чем началась запись"
    );
}

/// Негодный шейдер — событие с видом отказа и кадром, который его просил. Слов драйвера в записи нет.
#[test]
fn a_refused_shader_names_the_frame_that_asked_for_it() {
    let (_alone, recorder) = journal(Level::Events);
    let card = open();
    let trace = FrameTrace::ordered(None);
    let broken = ComputeSpec {
        label: "сломан",
        wgsl: "@compute @workgroup_size(1) fn main() { nothing(); }",
        entry: "main",
    };
    let refused = card.working_for(trace).create_compute_pipeline(&broken);
    assert_eq!(refused.err().unwrap().fault(), GpuFault::Shader);
    let snapshot = everything(recorder);
    let frame = Id::from(trace.frame.unwrap());
    let mut told = snapshot.records().filter(|one| one.is(&journal::REFUSED));
    let told = told.find(|one| one.causes().any(|cause| cause == frame));
    let number = journal::fault_number(GpuFault::Shader);
    assert_eq!(whole(&told.unwrap(), "fault"), number);
}

/// Не хватило памяти: видно подо что, сколько просили и сколько уже занято.
#[test]
fn a_shortage_of_memory_is_an_event() {
    let (_alone, recorder) = journal(Level::Events);
    // Строгая проверка сама ругается на такой размер, а речь здесь не о ней.
    let card = Gpu::headless(Validation::Off).unwrap();
    // Столько памяти нет ни у кого, даже у процессора, который изображает видеокарту.
    let wanted = 1 << 62;
    let refused = card.create_storage(Purpose::Simulation, wanted);
    assert_eq!(refused.err().unwrap().fault(), GpuFault::OutOfMemory);
    let snapshot = everything(recorder);
    let mut short = snapshot.records().filter(|one| one.is(&journal::EXHAUSTED));
    // О нехватке пишут и соседние проверки, но столько не просит никто из них.
    let short = short.find(|one| whole(one, "wanted") >= wanted as i64);
    let short = short.unwrap();
    assert_eq!(whole(&short, "purpose"), Purpose::Simulation as i64 + 1);
}

/// Запас, который уступает место: сколько у него просили и сколько он отдал, видно и в журнале.
struct Shelf {
    has: u64,
    asked: AtomicU64,
}

impl Evictable for Shelf {
    fn release_unused(&self, wanted: u64) -> u64 {
        self.asked.store(wanted, Ordering::Relaxed);
        self.has.min(wanted)
    }
}

/// Запасы подвинулись, но места всё равно мало: видно, сколько просили и сколько освободилось. Пока двигать нечего,
/// говорить не о чем.
#[test]
fn what_gave_way_and_how_much_was_wanted_are_not_mixed_up() {
    let (_alone, recorder) = journal(Level::Telemetry);
    let card = open();
    if card.memory().allowance.is_none() {
        // Такой драйвер о бюджете молчит, и заранее никого не вытесняют.
        return;
    }
    let evicted = |snapshot: &Snapshot| -> Vec<Record> {
        let records = snapshot.records();
        records.filter(|one| one.is(&journal::EVICTED)).collect()
    };
    let already = evicted(&everything(recorder)).len();
    let absurd = 1 << 50;
    assert!(card.make_room(absurd).is_err());
    assert_eq!(evicted(&everything(recorder)).len(), already);
    let shelf = Arc::new(Shelf {
        has: 4096,
        asked: AtomicU64::new(0),
    });
    let shared: Arc<dyn Evictable> = shelf.clone();
    card.add_evictable(Arc::downgrade(&shared));
    assert!(card.make_room(absurd).is_err());
    let told = evicted(&everything(recorder));
    let [told] = &told[already..] else {
        panic!("{told:?}");
    };
    let asked = shelf.asked.load(Ordering::Relaxed);
    assert_eq!(whole(told, "wanted"), asked as i64);
    assert_eq!(whole(told, "released"), 4096);
    // Место готовили под работу целиком, и назначение у неё ещё не названо.
    let snapshot = everything(recorder);
    let mut refused = snapshot.records().filter(|one| one.is(&journal::EXHAUSTED));
    let refused = refused.find(|one| whole(one, "wanted") == absurd as i64);
    assert_eq!(whole(&refused.unwrap(), "purpose"), 0);
}

/// Кадр монтажа в окне: отправлен, принят, пройден — разные записи, и ни одна не названа «показан».
#[test]
fn the_window_tells_what_became_of_the_frame() {
    let (_alone, recorder) = journal(Level::Events);
    let (card, mut output) =
        Gpu::with_headless_output(Size::new(64, 48), Validation::Strict).unwrap();
    let mut show = |frame: Option<FrameTrace>| {
        let mut picture = output.acquire().unwrap().unwrap();
        if let Some(frame) = frame {
            picture.carry(frame);
        }
        let mut recorder = card.recorder().unwrap();
        recorder.clear(picture.texture(), [0.0; 4]);
        let presented = output.present(recorder, picture, || {}).unwrap();
        assert!(matches!(presented, Presented::Accepted(_)));
        card.wait_idle(WAIT).unwrap();
    };
    show(None);
    let quiet = everything(recorder);
    let about_window = |record: &Record| record.label.name().starts_with("card.present");
    assert!(!quiet.records().any(|record| about_window(&record)));

    let frame = FrameTrace::ordered(None);
    show(Some(frame));
    // Судьбу узнают, когда окно берётся за следующий кадр.
    show(None);
    let number: FrameId = frame.frame.unwrap();
    let mut last = Vec::new();
    for _ in 0..200 {
        let snapshot = everything(recorder);
        let records = snapshot.records().filter(|record| record.is_about(number));
        last = records.map(|record| record.label.name()).collect();
        if last.len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        show(None);
    }
    let [sent, accepted, fate] = last[..] else {
        panic!("{last:?}");
    };
    assert_eq!(
        (sent, accepted),
        ("card.present.sent", "card.present.accepted")
    );
    // Без ответа драйвера судьба неизвестна, и так и сказано.
    let honest = ["card.present.passed", "card.present.unknown"];
    assert!(honest.contains(&fate), "{fate}");
    drop(show);
    drop(output);
    assert_eq!(card.complaints(), Vec::<String>::new());
}

/// Всё рассказанное видеокартой относится к её подсистеме: выключив её, молчание получают целиком.
#[test]
fn the_card_is_silenced_by_its_own_subsystem() {
    let (_alone, recorder) = journal(Level::Telemetry);
    recorder.set_level(Subsystem::Card, Level::Off);
    let card = open();
    let toil = Toil::new(&card);
    let written = recorder.status().written;
    let sent = pass(&card, &toil, SHORT, Some("в тишине"));
    card.wait(sent, WAIT).unwrap();
    assert_eq!(recorder.status().written, written);
}
