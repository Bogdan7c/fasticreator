//! Молчание: зависшую работу замечают и тогда, когда останавливать её никто не просил.
use super::*;

/// Сколько секунд здесь можно молчать. Меньше нельзя: на занятой машине и честный поток, бывает, не дождётся своей очереди целую секунду.
const LIMIT: u32 = 2;
/// За это время молчащего уже заметили бы.
pub(super) const LONG_ENOUGH: Duration = Duration::from_millis(3_500);

/// Замолчавшей не ждут дольше [`LIMIT`], а остановиться велят за секунду.
pub(super) fn soon_noticed() -> ClientSettings {
    ClientSettings {
        files_silent_seconds: LIMIT,
        downloads_silent_seconds: LIMIT,
        helpers_silent_seconds: LIMIT,
        stuck_seconds: 1,
        ..ClientSettings::default()
    }
}

/// Файл на диске, который перестал отвечать. Никто ничего не отменял, а следующая замена, с живого диска, дожидается своей очереди: зависшую работу
/// останавливает само ядро и говорит почему.
#[test]
fn a_dead_disk_does_not_hold_the_row_even_if_nobody_stops_it() {
    let disk = DeadDisk::with(&["dead.wav"]);
    let bench = Bench::within(soon_noticed(), |tools| tools.examine = disk.examine());
    let before = bench.document();
    let dead = bench.orders(bench.owner, relink::RELINK, bench.relink("/found/dead.wav"));
    disk.wait_for_reader("dead.wav");
    let voice = fake::voice();
    let next = bench.relink(voice.to_str().unwrap());
    let next = bench.orders(bench.owner, relink::RELINK, next);
    let state = bench.ended(dead);
    assert_eq!(why(&state), reasons::JOB_SILENT);
    let JobState::Failed { refusal } = state else {
        unreachable!()
    };
    assert_eq!(refusal.details["seconds"], LIMIT);
    let state = bench.ended(next);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    disk.wakes("dead.wav");
    let path = |document: &Project| {
        let source = document.media_source(bench.media).unwrap();
        std::fs::canonicalize(source.asset_path().unwrap()).unwrap()
    };
    assert_eq!(path(&bench.document()), path(&before), "голос лежит там же");
}

/// Файл, который диск отдаёт по капле, читают дольше предела молчания, и это не молчание: FFmpeg всё это время спрашивает, не пора ли бросить.
#[cfg(unix)]
#[test]
fn a_slow_file_is_not_silent() {
    let slow = media_engine::test_support::SlowFile::new("not-silent");
    let bench = Bench::within(soon_noticed(), |tools| {
        tools.examine = examine_files(Time::ZERO);
    });
    let relinking = bench.relink(slow.path().to_str().unwrap());
    let relinking = bench.orders(bench.owner, relink::RELINK, relinking);
    slow.wait_for_reader();
    std::thread::sleep(LONG_ENOUGH);
    let state = bench.job(relinking).state;
    assert!(is_running(&state), "{state:?}");
    let session = bench.host.session();
    session.cancel_job(bench.owner, relinking).unwrap();
    assert_eq!(bench.ended(relinking), JobState::Cancelled);
}

/// Помощник, которого завела работа, и тот, кого завёл он сам.
#[cfg(unix)]
fn helpers_of(bench: &Bench) -> Vec<u32> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let known = bench.processes.lock().unwrap().clone();
        if known.len() == 2 {
            return known;
        }
        assert!(Instant::now() < deadline, "помощник не сказал о себе");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Убитый, которого ещё не похоронила система, — уже не живой.
#[cfg(unix)]
fn is_alive(process: &u32) -> bool {
    let state = std::fs::read_to_string(format!("/proc/{process}/stat"));
    state.is_ok_and(|state| !state.contains(") Z "))
}

#[cfg(unix)]
fn wait_until_dead(processes: &[u32]) {
    let deadline = Instant::now() + PATIENCE;
    while processes.iter().any(is_alive) {
        assert!(
            Instant::now() < deadline,
            "процессы остались: {processes:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Программа заканчивает, а помощник просьбы остановиться не слышит. Пережить её он не должен: видеокарту и файлы держал бы процесс, о котором никто не
/// знает. Уходит и тот, кого завёл он сам.
#[cfg(unix)]
#[test]
fn no_helper_outlives_the_program() {
    let mut bench = Bench::new();
    bench.orders(bench.owner, "helper.ask", json!({}));
    let processes = helpers_of(&bench);
    bench.engine.close();
    assert!(!is_alive(&processes[0]), "помощник пережил программу");
    wait_until_dead(&processes);
}

/// Служба, помощник которой слышит просьбу остановиться, но не сразу: сперва он убирает за собой.
#[cfg(unix)]
struct Tidying {
    is_ready: Arc<AtomicBool>,
    /// Что он пишет, когда всё убрал.
    word: std::path::PathBuf,
}

#[cfg(unix)]
impl craft::Craft for Tidying {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "helper.tidy",
            summary: "Помощник, который за собой убирает.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        let mut command = std::process::Command::new("sh");
        command
            .args(["-c", r#"cat > /dev/null; sleep 0.2; echo tidy > "$0""#])
            .arg(&self.word)
            .stdin(std::process::Stdio::piped());
        let mut helper = underway.help(&mut command)?;
        self.is_ready.store(true, Ordering::SeqCst);
        while !underway.should_stop() {
            underway.wait_for_news();
        }
        drop(helper.input.take());
        while helper.is_over().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(underway::left())
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

/// Программа заканчивает, а помощник слышит и убирает за собой. Время на это у него есть: убивают только того, кто не послушался.
#[cfg(unix)]
#[test]
fn a_helper_has_time_to_tidy_up_at_the_end() {
    let folder = TempDir::new("tidy-helper");
    let word = folder.file("word");
    let is_ready = Arc::<AtomicBool>::default();
    let service = Tidying {
        is_ready: Arc::clone(&is_ready),
        word: word.clone(),
    };
    let mut bench = Bench::serving(Arc::new(Of(service)), |_| ());
    bench.orders(bench.owner, "helper.tidy", json!({}));
    let deadline = Instant::now() + PATIENCE;
    while !is_ready.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "помощник не родился");
        std::thread::sleep(Duration::from_millis(1));
    }
    bench.engine.close();
    assert_eq!(std::fs::read_to_string(&word).unwrap(), "tidy\n");
}

/// Помощник молчит и просьбы остановиться не слышит. Его убивают вместе с тем, кого завёл он сам, а поток, который его ждал, цел и берётся за следующую
/// работу.
#[cfg(unix)]
#[test]
fn a_silent_helper_is_killed_with_its_children() {
    let bench = Bench::within(soon_noticed(), |_| ());
    let hands = || bench.engine.works.row.as_ref().unwrap().crew().awaited();
    let before = hands();
    let job = bench.orders(bench.owner, "helper.ask", json!({}));
    let processes = helpers_of(&bench);
    assert_eq!(why(&bench.ended(job)), reasons::JOB_SILENT);
    bench.quiet("helper.ask");
    wait_until_dead(&processes);
    assert_eq!(hands(), before, "поток ни при чём, и менять его незачем");
    let next = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(next, "следующая", is_running);
}

/// Скачивание замолчало, а его же ждёт второй заказ. Останавливают того, кто молчит, а второй живёт и берётся за дело сам.
#[test]
fn a_silent_neighbour_does_not_take_the_waiting_with_it() {
    let bench = Bench::within(soon_noticed(), |_| ());
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let second = bench.orders(bench.owner, models::FETCH, input);
    assert_eq!(why(&bench.ended(first)), reasons::JOB_SILENT);
    let deadline = Instant::now() + PATIENCE;
    while bench.models.started().len() < 2 {
        assert!(Instant::now() < deadline, "второй за дело не взялся");
        std::thread::sleep(Duration::from_millis(1));
    }
    bench.models.finish(HOLDER, Ok(()));
    let state = bench.ended(second);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    assert_eq!(bench.models.started(), [HOLDER, HOLDER]);
}

/// Первый ушёл, а место не отпускает: завис вместе с диском. Второй ждёт его, сколько положено, и получает отказ с номером той работы, а не висит без
/// причины.
#[test]
fn a_neighbour_that_never_leaves_is_named() {
    let bench = Bench::impatient(4);
    bench.models.leave_slowly();
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let session = bench.host.session();
    session.cancel_job(bench.owner, first).unwrap();
    assert_eq!(bench.ended(first), JobState::Cancelled);
    let second = bench.orders(bench.owner, models::FETCH, input);
    let JobState::Failed { refusal } = bench.ended(second) else {
        panic!("ждать было некого");
    };
    assert_eq!(reason(&refusal), reasons::EXECUTORS_STUCK);
    assert_eq!(refusal.details["job"], first.0);
    bench.models.let_go(HOLDER);
}

/// Готовое ждёт человека, который расстаётся с проектом и думает дольше предела молчания. Работа не зависла, и её итог ложится, как только можно.
#[test]
fn a_ready_result_waits_for_the_person_as_long_as_it_takes() {
    let bench = Bench::within(soon_noticed(), |_| ());
    bench.host.refuse_edits(NoEdits::Parting);
    let job = bench.orders(bench.owner, "file.linger", json!({}));
    std::thread::sleep(LONG_ENOUGH);
    let state = bench.job(job).state;
    assert!(is_running(&state), "{state:?}");
    bench.host.accept_edits(NoEdits::Parting);
    let state = bench.ended(job);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
}

/// Понесли снова, а диск, на который смотрят перед сдачей, завис, и никто ничего не отменял. Замечает это само ядро, а соседний итог ложится.
#[test]
fn a_dead_disk_at_the_second_try_is_noticed_too() {
    let bench = Bench::within(soon_noticed(), |_| ());
    bench.host.refuse_edits(NoEdits::Parting);
    let both = [0, 1].map(|_| bench.orders(bench.owner, "file.linger", json!({})));
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "отложили", is_running);
    let [stuck, other] = bench.hangs_handing_in(both);
    bench.is_dead.store(false, Ordering::SeqCst);
    assert_eq!(why(&bench.ended(stuck)), reasons::JOB_SILENT);
    let state = bench.ended(other);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    bench.lingers.open();
}

/// Предел молчания — самый короткий, какой можно выбрать, а сосед качает дольше. Тот, кто его ждёт, не молчит: ждать живого — тоже дело.
#[test]
fn waiting_for_a_neighbour_is_not_silence_at_any_limit() {
    let limits = ClientSettings {
        downloads_silent_seconds: 1,
        ..soon_noticed()
    };
    let bench = Bench::within(limits, |_| ());
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let second = bench.orders(bench.owner, models::FETCH, input);
    let until = Instant::now() + LONG_ENOUGH;
    while Instant::now() < until {
        // Сосед жив, хотя сделанного не прибавляется: новостей от него у ждущего нет.
        bench.models.bring(HOLDER, 0);
        std::thread::sleep(Duration::from_millis(20));
    }
    for job in [first, second] {
        let state = bench.job(job).state;
        assert!(is_running(&state), "{state:?}");
    }
    bench.models.finish(HOLDER, Ok(()));
    for job in [first, second] {
        let state = bench.ended(job);
        assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    }
}

/// Скачивание ждёт ответа сервера дольше предела молчания. Срок у сети свой, и зависшим его не считают; перестал отвечать диск — считают.
#[test]
fn waiting_for_the_network_is_not_silence() {
    let bench = Bench::within(soon_noticed(), |_| ());
    let input = json!({ "models": [HOLDER] });
    let job = bench.orders(bench.owner, models::FETCH, input);
    bench.models.wait_for(HOLDER);
    bench.models.asks_network(HOLDER, true);
    std::thread::sleep(LONG_ENOUGH);
    let state = bench.job(job).state;
    assert!(is_running(&state), "{state:?}");
    bench.models.asks_network(HOLDER, false);
    assert_eq!(why(&bench.ended(job)), reasons::JOB_SILENT);
}
