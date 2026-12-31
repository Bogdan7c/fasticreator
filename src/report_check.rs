//! `fasticreator --check-report <папка>`: цел ли сохранённый отчёт о беде, читается ли и чего по нему не сказать. Ни окна, ни
//! проекта, ни видеокарты для этого не нужно, и в самой папке ничего не меняется.
//!
//! Папка пришла от чужого человека, поэтому ей не верят: ссылок и каналов в ней не открывают, а проверка кончается в срок, даже если диск
//! или сеть под ней молчат.
//!
//! Код возврата: 0 — отчёт цел и читается, 1 — с ним что-то не так, 2 — это не отчёт или его не назвали, 3 — за отведённое время ответа нет.
use crate::black_box::checking::{CheckedReport, check_report, told};
use recorder::OpenError;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    thread,
    time::Duration,
};

pub const FLAG: &str = "--check-report";
const WITHIN: &str = "--within";
/// Большой отчёт с обычного диска читается за секунды. Кому мало, называет своё время.
const USUAL_PATIENCE: Duration = Duration::from_secs(60);
const GOOD: u8 = 0;
const DAMAGED: u8 = 1;
const NOT_A_REPORT: u8 = 2;
const NOT_IN_TIME: u8 = 3;

type Checked = Result<CheckedReport, OpenError>;

pub fn run(args: &[String]) -> ExitCode {
    let Some((folder, within)) = asked(args) else {
        eprintln!(
            "{FLAG} <folder> [{WITHIN} <seconds>] needs one folder, the saved report. Without {WITHIN} it gives up after {} seconds.",
            USUAL_PATIENCE.as_secs()
        );
        return ExitCode::from(NOT_A_REPORT);
    };
    ExitCode::from(verdict(&folder, within))
}

fn asked(args: &[String]) -> Option<(PathBuf, Duration)> {
    match args {
        [folder] => Some((folder.into(), USUAL_PATIENCE)),
        [folder, within, seconds] if within == WITHIN => {
            let seconds = seconds.parse().ok().filter(|seconds| *seconds > 0)?;
            Some((folder.into(), Duration::from_secs(seconds)))
        }
        _ => None,
    }
}

/// Проверяет отчёт, рассказывает об этом и отвечает кодом возврата. Дольше `within` не ждёт.
pub(crate) fn verdict(folder: &Path, within: Duration) -> u8 {
    let folder = folder.to_path_buf();
    verdict_of(move || check_report(&folder), within)
}

/// Проверка идёт в своём потоке: застрявшее чтение не прервать, а ответить и выйти можно и мимо него.
fn verdict_of(check: impl FnOnce() -> Checked + Send + 'static, within: Duration) -> u8 {
    let (answer, answered) = mpsc::channel();
    let started = thread::Builder::new()
        .name("report-check".to_owned())
        .spawn(move || {
            // Ответа уже не ждут — значит, время вышло, и об этом сказано.
            let _ = answer.send(check());
        });
    if let Err(error) = started {
        eprintln!("The report cannot be checked: {error}");
        return NOT_A_REPORT;
    }
    match answered.recv_timeout(within) {
        Ok(Ok(checked)) => {
            print!("{}", told(&checked));
            if checked.is_good() { GOOD } else { DAMAGED }
        }
        Ok(Err(error)) => {
            eprintln!("{}", words_of(&error));
            // Порченая опись — беда отчёта, а не ошибка в имени папки.
            let is_damaged = matches!(error, OpenError::ManifestIsDamaged);
            if is_damaged { DAMAGED } else { NOT_A_REPORT }
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            eprintln!(
                "The check did not finish in {} seconds. {WITHIN} <seconds> gives it more time.",
                within.as_secs()
            );
            NOT_IN_TIME
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            eprintln!("The check failed inside the editor.");
            DAMAGED
        }
    }
}

fn words_of(error: &OpenError) -> String {
    match error {
        OpenError::NotAPackage => {
            "This is not a saved report, or saving it was interrupted.".to_owned()
        }
        OpenError::ManifestIsDamaged => "The list of files in this report is damaged.".to_owned(),
        OpenError::TooNew { format } => {
            format!("This report was saved by a newer editor (format {format}).")
        }
        OpenError::Storage(error) => format!("The report cannot be read: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|one| (*one).to_owned()).collect()
    }

    /// Чтение встало навсегда: ответ всё равно приходит, и в срок.
    #[test]
    fn a_check_that_hangs_is_given_up() {
        let (_never, forever) = mpsc::channel::<()>();
        let hangs = move || {
            let _ = forever.recv();
            Err(OpenError::NotAPackage)
        };
        assert_eq!(verdict_of(hangs, Duration::from_millis(50)), NOT_IN_TIME);
        let falls = || panic!("проверка роняет поток");
        assert_eq!(verdict_of(falls, USUAL_PATIENCE), DAMAGED);
    }

    #[test]
    fn the_time_can_be_chosen() {
        let folder = PathBuf::from("report");
        let own = asked(&words(&["report", "--within", "5"]));
        assert_eq!(own, Some((folder.clone(), Duration::from_secs(5))));
        assert_eq!(asked(&words(&["report"])), Some((folder, USUAL_PATIENCE)));
        for bad in [
            &["report", "--within", "0"][..],
            &["report", "--within", "soon"],
            &["report", "other"],
            &[],
        ] {
            assert_eq!(asked(&words(bad)), None, "{bad:?}");
        }
    }
}
