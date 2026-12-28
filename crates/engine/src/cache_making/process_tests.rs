//! Связь с помощником. Вместо него сценарии оболочки: видеокарта не нужна.
use super::*;
use std::sync::Arc;

fn task() -> CacheTask {
    CacheTask::Montage {
        project: "монтаж в две\nстроки".to_owned(),
        recipe: Default::default(),
    }
}

/// Помощник, который прочитал задание и дальше ведёт себя по сценарию.
fn run(script: &str, control: &Control, progress: &mut dyn FnMut(f32)) -> Result<(), Stop> {
    let arguments = ["-c".into(), format!("read -r task\n{script}").into()];
    make_with("sh".into(), &arguments, &task(), control, progress)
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
