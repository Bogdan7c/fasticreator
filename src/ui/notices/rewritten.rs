//! Слова о файлах, которые переписали под прежним именем, пока проект открыт.
use crate::session::services::media::renew::{LengthIs, Renewal};
use kernel::reasons;

/// Что стало с файлом `name`. `None` — на монтаже перемены не видно, и говорить не о чем: картинка и звук обновились сами.
pub(crate) fn rewritten_file(name: &str, renewal: &Renewal) -> Option<String> {
    if let Some(problem) = &renewal.problem {
        return Some(if problem == reasons::MEDIA_OTHER_KIND {
            format!(
                "“{name}” was replaced with a different kind of file, so its clips cannot use it."
            )
        } else {
            format!("“{name}” was replaced with a file that cannot be read.")
        });
    }
    let lost = renewal.lost.iter().map(|stream| match stream.as_str() {
        "video" => format!("“{name}” was replaced and has no picture any more."),
        _ => format!("“{name}” was replaced and has no sound any more."),
    });
    let mut said: Vec<String> = lost.collect();
    let lengths = renewal.length.zip(renewal.length_before);
    if let Some((now, before)) = lengths.filter(|_| renewal.length_is != LengthIs::Same) {
        let (now, before) = (minutes(now), minutes(before));
        let word = match renewal.length_is {
            LengthIs::Shorter => "shorter",
            LengthIs::Longer | LengthIs::Same => "longer",
        };
        said.push(format!(
            "“{name}” was replaced and is now {word}: {now} instead of {before}."
        ));
    }
    match renewal.clips_past_end {
        0 => {}
        1 => said.push("One clip reaches past its end and is empty there.".to_owned()),
        many => said.push(format!(
            "{many} clips reach past its end and are empty there."
        )),
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// Что осталось от прежнего видео.
pub(crate) struct FormerVideo<'a> {
    /// Имена предметов, за которыми что-то едет.
    pub(crate) paths: Vec<&'a str>,
    /// Сколько масок вырезают предмет, который показали на нём.
    pub(crate) cut_outs: usize,
}

/// Столько предметов называют по имени, об остальных говорят числом: строка читается одним взглядом. Не настройка: это длина одной строки, а весь список
/// виден в инспекторе.
const NAMED_AT_MOST: usize = 3;

/// Видео `name` подменили другим, а это посчитано по прежнему. `None` — говорить не о чем.
pub(crate) fn former_video(name: &str, left: &FormerVideo<'_>) -> Option<String> {
    let (named, rest) = left.paths.split_at(left.paths.len().min(NAMED_AT_MOST));
    let named: Vec<String> = named.iter().map(|name| format!("“{name}”")).collect();
    let mut names = named.join(", ");
    if !rest.is_empty() {
        names = format!("{names} and {} more", rest.len());
    }
    let paths = match left.paths.len() {
        0 => None,
        1 => Some(format!(
            "The path of {names} is from the previous video “{name}”: what follows it may miss."
        )),
        _ => Some(format!(
            "The paths of {names} are from the previous video “{name}”: what follows them may miss."
        )),
    };
    let cut_outs = match left.cut_outs {
        0 => None,
        1 => Some(format!(
            "The object cut out of “{name}” was picked in the previous video: check its mask."
        )),
        many => Some(format!(
            "{many} objects cut out of “{name}” were picked in the previous video: check their masks."
        )),
    };
    let said: Vec<String> = paths.into_iter().chain(cut_outs).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// Одной строкой о нескольких: подробности лежат под ней.
pub(crate) fn rewritten_files(count: usize) -> String {
    format!("{count} replaced files differ from before.")
}

/// Длина файла с десятыми: после пересохранения расходятся и на доли секунды.
fn minutes(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (whole, tenth) = (tenths / 10, tenths % 10);
    format!("{}:{:02}.{tenth}", whole / 60, whole % 60)
}
