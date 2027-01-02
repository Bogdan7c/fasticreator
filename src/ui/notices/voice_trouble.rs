//! Беда записи голоса словами. Строка сообщений узкая и хвост обрезает, поэтому первым стоит то, чего уже не вернуть: сколько сказанного пропало. Где лежит остальное и почему так вышло, читают в
//! подсказке.
use media_engine::{recording::LostSound, time::MediaTime};
use std::path::Path;

/// Одна беда.
#[derive(Debug, Clone)]
pub(crate) struct VoiceTrouble {
    pub lost: LostSound,
    /// Что случилось, одной короткой фразой.
    pub what: String,
    /// Она же целиком: с путями и причинами.
    pub whole: String,
}

impl VoiceTrouble {
    /// Дубля на монтаже нет, а записанное цело: человек знает, где его искать.
    pub(crate) fn kept_aside(names: &str, folder: &Path, why: &str, lost: LostSound) -> Self {
        Self {
            lost,
            what: format!("{why} {names} is kept as a file."),
            whole: format!(
                "{why}{} {names} is kept in {}.",
                voice_lost(lost),
                folder.display()
            ),
        }
    }

    /// Дубля не вышло, а сказанное на диске цело. Вопрос, вернуть ли его, задают следом.
    pub(crate) fn cut_off(why: &str, folder: &Path, lost: LostSound) -> Self {
        Self {
            lost,
            what: format!("The recording was cut off: {why} The rest is kept as a file."),
            whole: format!(
                "The recording was cut off: {why} What was said is kept in {}.{}",
                folder.display(),
                voice_lost(lost)
            ),
        }
    }

    /// Не осталось и файла.
    pub(crate) fn nothing_left(why: String, lost: LostSound) -> Self {
        Self {
            lost,
            whole: format!("{why}{}", voice_lost(lost)),
            what: why,
        }
    }
}

/// Все беды сразу: слова для строки и для подсказки. Строка у них одна, и вторая не ждёт, пока прочтут первую.
pub(crate) fn voice_troubles(all: &[VoiceTrouble]) -> (String, String) {
    let lost = all.iter().map(|own| own.lost.whole());
    let lost = lost.fold(MediaTime::ZERO, MediaTime::saturating_add);
    let first = match (lost > MediaTime::ZERO, all.len()) {
        (true, 0 | 1) => format!("{} of sound is lost. ", seconds(lost)),
        (true, many) => format!("{} of sound is lost in {many} recordings. ", seconds(lost)),
        (false, 0 | 1) => String::new(),
        (false, many) => format!("{many} recordings need a look. "),
    };
    let what: Vec<_> = all.iter().map(|own| &*own.what).collect();
    let whole: Vec<_> = all.iter().map(|own| &*own.whole).collect();
    (first + &what.join(" "), whole.join("\n"))
}

fn seconds(time: MediaTime) -> String {
    // Меньше сотой не бывает: «пропало 0.00 с» звучало бы как «ничего».
    format!("{:.2} s", time.as_secs_f64().max(0.01))
}

/// Сколько сказанного пропало и почему. Пусто — не пропало ничего.
pub(crate) fn voice_lost(lost: LostSound) -> String {
    let causes = [
        (lost.by_disk, "the disk did not keep up"),
        (lost.by_card, "the sound card skipped"),
    ];
    let causes = causes.iter().filter(|(time, _)| *time > MediaTime::ZERO);
    let causes = causes.map(|(time, why)| format!(" {} of sound is lost: {why}.", seconds(*time)));
    causes.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trouble(lost: f64) -> VoiceTrouble {
        let lost = LostSound {
            by_disk: MediaTime::from_secs_f64(lost),
            ..LostSound::default()
        };
        VoiceTrouble::kept_aside(
            "Voice 1",
            Path::new("/long/way"),
            "The place is gone.",
            lost,
        )
    }

    /// Пропажа — первые слова, сколько бы бед ни было, а путь в узкую строку не лезет.
    #[test]
    fn the_loss_comes_first_and_the_path_stays_in_the_hint() {
        let (line, hint) = voice_troubles(&[trouble(0.5)]);
        assert!(
            line.starts_with("0.50 s of sound is lost. The place"),
            "{line}"
        );
        assert!(!line.contains("/long/way") && hint.contains("/long/way"));
        assert!(hint.contains("the disk did not keep up"), "{hint}");
        let (line, hint) = voice_troubles(&[trouble(0.5), trouble(0.25)]);
        assert!(line.starts_with("0.75 s of sound is lost in 2 recordings."));
        assert_eq!(hint.lines().count(), 2);
        let (line, _) = voice_troubles(&[trouble(0.0)]);
        assert!(line.starts_with("The place is gone."), "{line}");
        let (line, _) = voice_troubles(&[trouble(0.0), trouble(0.0)]);
        assert!(line.starts_with("2 recordings need a look."), "{line}");
    }
}
