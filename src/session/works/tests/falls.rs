//! Готовые кадры отрезка рисует один помощник: падение, которое он посчитал, нужно всем кускам с самого начала, и кодер в его процессе один.
//!
//! Помощник здесь — сценарий оболочки: процессы, просьбы и кодер настоящие, а рисовать ему нечего.
use super::{
    cache_lab::{Lab, until},
    *,
};
use crate::{
    cache_making::Helper,
    engine::{ahead::frames::WhichFrames, cache_kind::CacheKind},
    session::services::{ahead::prepare::PREPARE, media::cache::CLEAR},
};
use std::path::{Path, PathBuf};

/// Что делает помощник на каждый кусок. `$at` — какой он у этого процесса по счёту. Проба формата, которую служба замеров заводит после
/// неудачи, куском не считается: она идёт своим чередом и в журнал кусков не пишется.
struct Script(&'static str);

/// Нарисовал и ждёт следующего.
const DRAWS: &str = r#"echo '{"rests":null}'"#;

impl Lab {
    /// Монтаж из кусков по три секунды, и рисует их вот этот помощник.
    fn falling(script: Script) -> (Self, PathBuf) {
        let folder = TempDir::new("falling-helper");
        let log = folder.file("log");
        let script = format!(
            r#"at=0; log={}
            while read -r line; do
                case "$line" in
                    hold|go) continue;;
                    *'"kind":"trial"'*) echo $$ >> $log.trials; echo '{{"rests":null}}'; continue;;
                esac
                at=$((at+1)); echo $$ >> $log
                {}
            done"#,
            log.display(),
            script.0
        );
        let lab = Self::with_making(Arc::new(move |task, helper, minder, say| {
            // Сценарий подставляют новому: тот, кто остался, уже его.
            if !helper.is_resting() {
                *helper = Helper::run_by("sh".into(), vec!["-c".into(), script.clone().into()]);
            }
            let _keeps = &folder;
            helper.make(task, minder, say)
        }));
        lab.holds_three_clips();
        lab.wants(WhichFrames::OnlyAsked);
        (lab, log)
    }

    fn prepares(&self) -> JobId {
        // Последний клип просит убрать шум, и до него не доходят: плёнок этот помощник не пишет.
        let three = json!({ "frames": { "range": { "start": "0s", "end": "7.9s" } } });
        self.bench.orders(self.bench.owner, PREPARE, three)
    }

    fn ready(&self, job: JobId) -> u64 {
        let JobState::Done { result } = self.bench.ended(job) else {
            panic!("просьба не кончилась");
        };
        let told = result.unwrap();
        told["prepared"].as_array().unwrap().last().unwrap()["ready"]
            .as_u64()
            .unwrap()
    }
}

/// Какой процесс рисовал каждый кусок, по порядку.
fn processes(log: &Path) -> Vec<u32> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.lines().map(|line| line.parse().unwrap()).collect()
}

/// Сколько раз перепроверяли формат.
fn trials(log: &Path) -> usize {
    processes(&log.with_extension("trials")).len()
}

fn is_alive(process: u32) -> bool {
    Path::new("/proc").join(process.to_string()).exists()
}

/// Весь отрезок рисует один процесс, и, когда работа кончилась, его уже нет, а кодер свободен.
#[test]
fn one_helper_draws_the_whole_fall() {
    let (lab, log) = Lab::falling(Script(DRAWS));
    assert_eq!(lab.ready(lab.prepares()), 3);
    let all = processes(&log);
    assert_eq!(all, [all[0]; 3]);
    assert!(!is_alive(all[0]));
    assert!(lab.attention.borrow_coder().is_some());
}

/// Помощник погиб на втором куске. Готовое остаётся, и новый начинает с того, что не дорисовано.
#[test]
fn whoever_comes_after_a_dead_helper_starts_from_the_last_ready_part() {
    let dies = r#"[ $at = 2 ] && [ ! -e "$log.died" ] && { : > "$log.died"; exit 3; }
                echo '{"rests":null}'"#;
    let (lab, log) = Lab::falling(Script(dies));
    assert_eq!(lab.ready(lab.prepares()), 3);
    let all = processes(&log);
    let (dead, fresh) = (all[0], all[2]);
    assert_eq!(all, [dead, dead, fresh, fresh]);
    assert_ne!(dead, fresh);
}

/// Кусок не выходит и у свежего помощника — виноват он сам. Остальные это не задевает.
#[test]
fn a_part_that_nobody_can_draw_is_named_failed() {
    let fails = r#"[ "${line#*\"part\":1,}" != "$line" ] && exit 3; echo '{"rests":null}'"#;
    let (lab, log) = Lab::falling(Script(fails));
    assert_eq!(lab.ready(lab.prepares()), 2);
    // Подозрение падает и на формат: его перепроверяет ещё один помощник, уже после просьбы. Дожидаются и его, чтобы счёт кусков от него не зависел.
    until("пробы формата", || trials(&log) == 1);
    assert_eq!(processes(&log).len(), 4, "его пробуют дважды");
}

/// Посреди отрезка заказали видео: помощник уходит, кодер достаётся видео, а потом рисует новый — с того же места.
#[test]
fn a_video_takes_the_coder_in_the_middle_of_a_fall() {
    let waits =
        r#"[ $at = 2 ] && { while read -r word; do :; done; exit; }; echo '{"rests":null}'"#;
    let (lab, log) = Lab::falling(Script(waits));
    let job = lab.prepares();
    until("второго куска", || processes(&log).len() == 2);
    let video = lab.orders_a_video();
    let helper = processes(&log)[0];
    until("помощник ушёл", || !is_alive(helper));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(processes(&log).len(), 2, "рядом с видео никто не рисует");
    lab.desk.queue().cancel(video);
    lab.attention.stir();
    until("нового помощника", || {
        processes(&log).len() == 4
    });
    let all = processes(&log);
    let (before, after) = (all[0], all[2]);
    assert_eq!(all, [before, before, after, after]);
    assert_ne!(before, after);
    let session = lab.bench.host.session();
    session.cancel_job(lab.bench.owner, job).unwrap();
}

/// Плёнки, из которых рисуют, стёрли между кусками: помощник собрал монтаж ещё с ними, и дальше рисует новый.
#[test]
fn a_helper_that_remembers_what_was_cleared_is_let_go() {
    let (lab, log) = Lab::falling(Script("sleep 0.2; echo '{\"rests\":null}'"));
    let job = lab.prepares();
    until("первого куска", || !processes(&log).is_empty());
    let clear = json!({ "kinds": [CacheKind::CleanFootage] });
    let clearing = lab.bench.orders(lab.bench.owner, CLEAR, clear);
    assert!(matches!(lab.bench.ended(clearing), JobState::Done { .. }));
    assert_eq!(lab.ready(job), 3);
    let all = processes(&log);
    assert_ne!(all.first(), all.last());
}
