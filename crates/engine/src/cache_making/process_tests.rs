//! Связь с помощником. Вместо него сценарии оболочки: видеокарта не нужна.
use super::*;
use crate::cache_making::OpenMontage;
use crate::journal::{HELPER, HELPER_FAILED, Helper as Kind, heard};
use crate::{
    ahead::frames::FramesShelf,
    cache_making::FramesTask,
    mask_making::FilmPart,
    model::project::{Project, TrackKind},
    shelves::Shelves,
    test_support::{DirectEdits as _, TempDir},
};
use media_engine::{
    films::{FilmFormat, FilmQuality, FilmStyle},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::PixelSize,
};
use std::{path::Path, sync::Arc};

fn task() -> CacheTask {
    CacheTask::Montage {
        project: "монтаж в две\nстроки".to_owned(),
        part: FilmPart::new(
            MediaRange::new(MediaTime::ZERO, MediaTime::from_ticks(1)),
            FrameRate {
                numerator: 30,
                denominator: 1,
            },
        ),
        recipe: Default::default(),
    }
}

/// Помощник, который прочитал задание и дальше ведёт себя по сценарию.
fn run(script: &str, control: &Control, progress: &mut dyn FnMut(f32)) -> Result<(), Stop> {
    let arguments = ["-c".into(), format!("read -r task\n{script}").into()];
    Helper::run_by("sh".into(), arguments.into()).make(&task(), control, progress)
}

#[test]
fn the_helper_gets_the_whole_task_and_tells_how_it_goes() {
    let copy = std::env::temp_dir().join(format!("fasticreator-cache-task-{}", std::process::id()));
    let script = format!(
        r#"printf '%s' "$task" > {}
        echo 'слова драйвера'
        echo '{{"progress":0.25}}'
        echo '"finished"'"#,
        copy.display()
    );
    let mut shares = Vec::new();
    let outcome = run(&script, &Control::default(), &mut |share| {
        shares.push(share)
    });
    assert_eq!((outcome, shares), (Ok(()), vec![0.25]));
    let text = std::fs::read(&copy).unwrap();
    assert_eq!(serde_json::from_slice::<CacheTask>(&text).unwrap(), task());
    std::fs::remove_file(copy).unwrap();
}

#[test]
fn a_reason_and_a_sudden_death_are_both_failures() {
    let mut quiet = |_| {};
    let told = run(
        r#"echo '{"failed":"No space"}'"#,
        &Control::default(),
        &mut quiet,
    );
    assert_eq!(told, Err(Stop::from("No space".to_owned())));
    let died = run("exit 3", &Control::default(), &mut quiet);
    assert!(matches!(died, Err(Stop::Failed(_))), "{died:?}");
}

#[test]
fn the_helper_waits_when_asked_and_goes_on_later() {
    // Помощник пересказывает просьбы своим прогрессом.
    let script = r#"
        echo '{"progress":0.1}'
        read -r word; [ "$word" = hold ] && echo '{"progress":0.2}'
        read -r word; [ "$word" = go ] && echo '{"progress":0.3}'
        echo '"finished"'"#;
    let control = Control::default();
    let mut shares = Vec::new();
    let outcome = run(script, &control, &mut |share| {
        shares.push(share);
        control.hold.store(share < 0.15, Ordering::Relaxed);
    });
    assert_eq!((outcome, shares), (Ok(()), vec![0.1, 0.2, 0.3]));
}

#[test]
fn a_cancelled_helper_sees_a_closed_channel() {
    let control = Arc::new(Control::default());
    let script = r#"echo '{"progress":0.1}'; read -r word || echo '"cancelled"'"#;
    let heard = control.clone();
    let outcome = run(script, &control, &mut |_| {
        heard.cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(outcome, Err(Stop::Cancelled));
}

/// Кадры куска с этим номером. `film` — какого монтажа.
fn frames(film: &Project, part: i64) -> CacheTask {
    let montage = OpenMontage::of(film, &Shelves::within("/nonexistent")).unwrap();
    let size = PixelSize {
        width: 320,
        height: 180,
    };
    let style = FilmStyle {
        format: FilmFormat::Av1,
        quality: FilmQuality::High,
    };
    let look = (size, style);
    CacheTask::Frames(FramesTask::of_part(
        montage,
        FramesShelf::Playback,
        part,
        look,
    ))
}

/// Помощник, который помнит падение: каждое дело он записывает вместе со своим номером и ждёт следующего. На `dies_at` по счёту падает.
fn faller(log: &Path, dies_at: usize) -> Helper {
    let script = format!(
        r#"at=0
        while read -r line; do
            case "$line" in hold|go) continue;; esac
            at=$((at+1)); echo $$ >> {}
            [ $at = {dies_at} ] && exit 3
            echo '{{"rests":null}}'
        done"#,
        log.display()
    );
    Helper::run_by("sh".into(), vec!["-c".into(), script.into()])
}

fn processes(log: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(log).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// Пока помощник помнит посчитанное, следующий кусок того же монтажа достаётся ему же. Другой монтаж он не знает, и к нему идёт новый.
#[test]
fn whoever_counted_the_fall_draws_the_next_part_too() {
    let folder = TempDir::new("resting-helper");
    let log = folder.file("log");
    let mut helper = faller(&log, 9);
    let (film, control) = (Project::new(Default::default()), Control::default());
    for part in 0..3 {
        assert_eq!(
            helper.make(&frames(&film, part), &control, &mut |_| ()),
            Ok(())
        );
        assert!(helper.is_resting());
    }
    let mut other = film.clone();
    other.add_track(TrackKind::Video, "V1");
    assert_eq!(
        helper.make(&frames(&other, 3), &control, &mut |_| ()),
        Ok(())
    );
    let [first, second, third, fourth] = &processes(&log)[..] else {
        panic!("по одному делу на строку");
    };
    assert_eq!((first, second), (second, third));
    assert_ne!(third, fourth);
    let is_alive = |own: &str| Path::new("/proc").join(own).exists();
    assert!(
        !is_alive(first),
        "прежнего отпустили раньше, чем завели нового"
    );
    helper.leaves(&control);
    assert!(!helper.is_resting() && !is_alive(fourth));
}

/// Умер, пока рисовал, — о куске это ещё ничего не говорит, и на следующее дело заводят нового.
#[test]
fn a_helper_that_died_is_not_asked_again() {
    let folder = TempDir::new("dying-helper");
    let log = folder.file("log");
    let mut helper = faller(&log, 2);
    let (film, control) = (Project::new(Default::default()), Control::default());
    let mut makes = |part| helper.make(&frames(&film, part), &control, &mut |_| ());
    assert_eq!(makes(0), Ok(()));
    assert!(matches!(makes(1), Err(Stop::Failed(_))));
    assert_eq!(makes(1), Ok(()));
    let all = processes(&log);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0], all[1]);
    assert_ne!(all[1], all[2]);
}

/// Помощник — отдельный процесс, и сам в общий журнал не пишет: о его деле рассказывает тот, кто его ждал.
#[test]
fn whoever_waits_for_the_helper_tells_how_it_ended() {
    let told = |script: &str| {
        let work = || run(script, &Control::default(), &mut |_| {});
        let (_, records) = heard::while_doing(work);
        let named = |label| records.iter().filter(move |record| record.is(label));
        let begun: Vec<_> = named(&HELPER).collect();
        let [begun, ended] = begun[..] else {
            panic!("у помощника одно начало и один конец: {begun:?}");
        };
        assert_eq!(heard::whole(begun, "kind"), Kind::CacheMaking as i64);
        let troubles = named(&HELPER_FAILED).count();
        (heard::whole(ended, "result"), troubles)
    };
    let done = told(r#"echo '"finished"'"#);
    assert_eq!(done, (HelperIs::Done as i64, 0));
    assert_eq!(told("exit 3"), (HelperIs::Failed as i64, 1));
}
