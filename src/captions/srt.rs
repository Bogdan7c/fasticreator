//! Субтитры в виде SRT: их понимают видеохостинги и проигрыватели.
use crate::model::time::{TICKS_PER_SECOND, Time, TimeRange};
use std::{
    fmt::Write as _,
    fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io,
    path::Path,
};

/// Файл SRT, который осталось записать.
pub struct SrtFile {
    text: String,
    count: usize,
}

impl SrtFile {
    pub fn of<'a>(subtitles: impl IntoIterator<Item = (TimeRange, &'a str)>) -> Self {
        let subtitles = subtitles.into_iter();
        let subtitles: Vec<_> = subtitles.filter(|(_, text)| is_shown(text)).collect();
        Self {
            count: subtitles.len(),
            text: srt_text(subtitles),
        }
    }

    /// Сколько в нём субтитров.
    pub const fn count(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Отпечаток всего, что в файле.
    pub fn print(&self) -> u64 {
        let mut print = DefaultHasher::new();
        self.text.hash(&mut print);
        print.finish()
    }

    /// Есть ли папка, куда его просят положить. Заводить её из-за опечатки в пути незачем.
    pub fn has_folder(place: &Path) -> bool {
        place.parent().is_some_and(Path::is_dir)
    }

    /// Пишет его в уже заведённый черновик. Место черновику даёт тот, кто его завёл.
    pub fn write(&self, draft: &Path) -> io::Result<()> {
        fs::write(draft, &self.text)
    }
}

fn is_shown(text: &str) -> bool {
    !text.trim().is_empty()
}

/// Текст файла. Подписи нумеруются по порядку показа; пустые пропускаются.
fn srt_text<'a>(subtitles: impl IntoIterator<Item = (TimeRange, &'a str)>) -> String {
    let mut subtitles: Vec<_> = subtitles
        .into_iter()
        .filter(|(_, text)| is_shown(text))
        .collect();
    subtitles.sort_by_key(|(range, _)| (range.start(), range.end()));
    let mut file = String::new();
    for (number, (range, text)) in (1..).zip(subtitles) {
        let (start, end) = (moment(range.start()), moment(range.end()));
        // Запись в строку не отказывает.
        let _ = writeln!(file, "{number}\n{start} --> {end}");
        // Пустая строка внутри подписи означала бы её конец.
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let _ = writeln!(file, "{}", line.trim());
        }
        file.push('\n');
    }
    file
}

/// Часы, минуты, секунды и тысячные: `01:02:03,456`.
fn moment(at: Time) -> String {
    let milliseconds = i128::from(at.ticks().max(0)) * 1000 + i128::from(TICKS_PER_SECOND) / 2;
    let milliseconds = milliseconds / i128::from(TICKS_PER_SECOND);
    let (seconds, rest) = (milliseconds / 1000, milliseconds % 1000);
    let (minutes, hours) = (seconds / 60 % 60, seconds / 3600);
    format!("{hours:02}:{minutes:02}:{:02},{rest:03}", seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: f64, end: f64) -> TimeRange {
        let at = |seconds| Time::try_from_secs_f64(seconds).unwrap();
        TimeRange::new(at(start), at(end)).unwrap()
    }

    #[test]
    fn subtitles_become_numbered_blocks_in_order() {
        let text = srt_text([
            (range(3661.5, 3662.0), "Вторая\nв две строки"),
            (range(0.04, 1.9996), "Первая"),
            (range(2.0, 3.0), "  \n"),
        ]);
        let expected = "1\n00:00:00,040 --> 00:00:02,000\nПервая\n\n\
                        2\n01:01:01,500 --> 01:01:02,000\nВторая\nв две строки\n\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn an_empty_line_does_not_break_a_subtitle_in_two() {
        let text = srt_text([(range(0.0, 1.0), "Раз\n\n два ")]);
        assert_eq!(text, "1\n00:00:00,000 --> 00:00:01,000\nРаз\nдва\n\n");
        assert_eq!(srt_text([]), "");
    }
}
