//! Слова о работе, которой не место в своём файле.
use crate::{
    refusal_words::not_kept_text,
    session::{
        project::{Lost, NotSafe, Offered},
        services::media::unfinished::FoundVoice,
    },
    ui::when::when,
};
use std::{path::Path, time::SystemTime};

pub const CHANGED_OUTSIDE_TITLE: &str = "This file was changed by another program.";
/// Чего стоит каждый ответ: два из трёх оставляют чью-то работу.
pub const CHANGED_OUTSIDE_QUESTION: &str = "Save your version under another name, replace the changed file with it, \
     or open the changed file. In that case your version is kept as a copy.";
/// То же в шапке, рядом с именем.
pub const CHANGED_OUTSIDE_STATE: &str = "Changed by another program";
pub const SAVE_AS: &str = "Save as\u{2026}";
pub const REPLACE_FILE: &str = "Replace it";
pub const OPEN_THAT_VERSION: &str = "Open that version";

pub const OPEN_ELSEWHERE_TITLE: &str = "This project is already open in another window.";
pub const OPEN_ELSEWHERE_QUESTION: &str =
    "That window saves the file. Your changes can be saved under another name.";

pub const OPEN_ELSEWHERE_STATE: &str = "Open in another window";

pub const LOCK_UNREADABLE_TITLE: &str = "Another user may have this project open.";
pub const LOCK_UNREADABLE_QUESTION: &str = "The lock file beside the project belongs to them and cannot be read, so nothing is \
     written to the project. Your changes can be saved under another name.";
pub const LOCK_UNREADABLE_STATE: &str = "Locked by another user";

/// Открыли копию спасённой работы.
pub const RESCUED_HINT: &str = "It has no file of its own until you save it.";

/// То же, а файл, где она жила, записали уже после неё.
pub const RESCUED_IS_OLDER_HINT: &str = "The file it came from is newer than this copy, so it gets a name of its own until you \
     save it.";

/// Имя спасённой работы, под прежним именем которой лежит работа поновее.
pub fn rescued_name(name: &str) -> String {
    format!("{name} (recovered)")
}

pub const HOMELESS_TITLE: &str = "Your work could not be saved anywhere.";
pub const ONLY_FOR_NOW_TITLE: &str = "Your work is kept only until the computer restarts.";

pub const LOST_TITLE: &str = "Some work could not be saved last time.";
pub const LOST_SEEN: &str = "OK";

pub const UNFINISHED_VOICES_TITLE: &str = "A voice recording was cut off.";
pub const RESTORE_VOICES: &str = "Restore";
pub const VOICE_NOT_RESTORED: &str =
    "The recording could not be restored. Its file is still in place.";

pub const VOICE_STAYS_WITH_ITS_PROJECT: &str = "The voice recording was for the project you closed, so it was not added here. Open that project and it will be offered again.";

pub const DISCARD_VOICES: &str = "Remove\u{2026}";
pub const UNWANTED_VOICES_TITLE: &str = "Move to the trash?";
pub const VOICES_TO_TRASH: &str = "Move to trash";
pub const VOICE_IN_TRASH: &str = "The recording is in the trash.";
pub const ANOTHER_VOICE_IN_PLACE: &str =
    "Another recording is in its place now, so nothing was removed.";
pub const VOICE_NOT_IN_TRASH: &str =
    "The recording could not be moved to the trash. Its file is still in place.";

fn lengths_of(found: &[FoundVoice]) -> Vec<String> {
    let length = |own: &FoundVoice| {
        let whole = own.seconds.max(0.0) as u64;
        format!("{}:{:02}", whole / 60, whole % 60)
    };
    found.iter().map(length).collect()
}

/// Что именно уйдёт в корзину.
pub fn unwanted_voices_text(found: &[FoundVoice]) -> String {
    match &lengths_of(found)[..] {
        [one] => format!(
            "{one} of sound leaves the recordings folder. It can be taken back from the trash."
        ),
        many => format!(
            "{} recordings leave the recordings folder: {}. They can be taken back from the trash.",
            many.len(),
            many.join(", ")
        ),
    }
}

/// Что нашлось и что будет с этим, если вернуть.
pub fn unfinished_voices_text(found: &[FoundVoice]) -> String {
    let lengths = lengths_of(found);
    let what = match &lengths[..] {
        [one] => format!("{one} of sound was not saved to the end."),
        many => format!(
            "{} recordings were not saved to the end: {}.",
            many.len(),
            many.join(", ")
        ),
    };
    format!(
        "{what} Everything said until then can be restored and added to the library of this project."
    )
}

pub fn voice_restored(file: &Path) -> String {
    let name = file.file_stem().unwrap_or(file.as_os_str());
    format!(
        "{} is restored. It is in the library.",
        name.to_string_lossy()
    )
}

/// Лечь в свой проект она успела, а открыт уже другой.
pub fn voice_restored_before(file: &Path) -> String {
    let name = file.file_stem().unwrap_or(file.as_os_str());
    format!(
        "{} is restored. It is in the library of the project you closed.",
        name.to_string_lossy()
    )
}

/// Вопрос о работе, которой не нашлось надёжного места.
#[derive(Debug)]
pub struct HomelessWords {
    pub title: &'static str,
    pub text: String,
    /// Кнопка, после которой окно закроется как есть.
    pub close: &'static str,
}

/// Почему не вышло, говорят до того, как человек выберет место.
pub fn homeless_words(why: &NotSafe) -> HomelessWords {
    match why {
        NotSafe::Nowhere(why) => HomelessWords {
            title: HOMELESS_TITLE,
            text: format!(
                "Fasticreator was asked to close, but {}. Save the project on another disk, or it will be lost.",
                not_kept_text(why)
            ),
            close: "Close without saving",
        },
        NotSafe::UntilRestart { copy, why } => HomelessWords {
            title: ONLY_FOR_NOW_TITLE,
            text: format!(
                "Fasticreator was asked to close, but {}. A temporary copy is in {}. Save the project on another disk to keep it.",
                not_kept_text(why),
                copy.display()
            ),
            close: "Close anyway",
        },
    }
}

/// Страховочной копии нет места. Работа пока только в памяти, и человек должен об этом знать.
pub fn no_safety_copy_text(why: &NotSafe) -> String {
    let (NotSafe::Nowhere(why) | NotSafe::UntilRestart { why, .. }) = why;
    format!(
        "No safety copy of your work: {}. Save the project to keep it.",
        not_kept_text(why)
    )
}

/// Приписка к состоянию проекта в шапке, пока работы нет ни в файле, ни в надёжной копии.
pub const NO_SAFETY_COPY_STATE: &str = "no safety copy";
pub const NO_SAFETY_COPY_HINT: &str = "Your latest work is only in the memory of the editor. No folder takes a safety copy of it. Save the project on another disk.";

pub fn lost_work_text(lost: &[&Lost]) -> String {
    let lines = lost
        .iter()
        .map(|lost| format!("\u{201c}{}\u{201d}: {}.", lost.project, lost.why));
    lines.collect::<Vec<_>>().join("\n")
}

pub const KEPT_COPY_TITLE: &str = "Fasticreator kept a copy of your unsaved work.";
pub const OPEN_COPY: &str = "Open";
pub const SHOW_IN_FOLDER: &str = "Show in folder";
/// Копия остаётся, и о ней спросят в следующий раз.
pub const COPY_LATER: &str = "Later";

/// Какие это копии и когда их оставили. Открывают первую, самую свежую. `silent` — сколько мест ещё не ответило: там может найтись и новее.
pub fn kept_copy_text(copies: &[Offered], missed: Missed, now: SystemTime) -> String {
    let still = match missed.silent {
        0 => None,
        1 => Some("Still looking in one more folder: a newer copy may turn up there.".to_owned()),
        silent => Some(format!(
            "Still looking in {silent} more folders: a newer copy may turn up there."
        )),
    };
    let unread = (missed.unread > 0).then(|| unread_copies_text(missed.unread));
    let found = found_copies_text(copies, now);
    let parts: Vec<_> = [Some(found), still, unread].into_iter().flatten().collect();
    parts.join(" ")
}

/// Чего поиск не увидел.
#[derive(Debug, Clone, Copy, Default)]
pub struct Missed {
    /// Места, которые ещё не ответили.
    pub silent: usize,
    /// Места и копии, которые не прочлись.
    pub unread: usize,
}

/// О том, что не прочлось. Копию это не тронуло, и «её нет» не значит.
pub fn unread_copies_text(count: usize) -> String {
    match count {
        1 => {
            "One place with safety copies could not be read: a copy may still be there.".to_owned()
        }
        count => {
            format!(
                "{count} places with safety copies could not be read: a copy may still be there."
            )
        }
    }
}

fn found_copies_text(copies: &[Offered], now: SystemTime) -> String {
    let name = |offered: &Offered| {
        let stem = offered.copy.path.file_stem().unwrap_or_default();
        let when = when(offered.kept_at, now);
        format!("\u{201c}{}\u{201d}, {when}", stem.display())
    };
    match copies {
        [] => String::new(),
        [only] => format!("{}.", name(only)),
        [newest, older @ ..] => {
            let (count, noun) = match older.len() {
                1 => ("One".to_owned(), "copy is"),
                count => (count.to_string(), "copies are"),
            };
            format!(
                "{}, is the latest. {count} older {noun} in the folder.",
                name(newest)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_file::{FilePrint, WorkMark, WorkMarks};

    #[test]
    fn copies_are_named_by_their_projects_and_their_time() {
        let now = SystemTime::now();
        let mark = WorkMark::of_unmarked(FilePrint::of(&[]));
        let copies = [
            "/x/Trip 2.fcreator",
            "/x/Trip.fcreator",
            "/x/Untitled.fcreator",
        ];
        let copies = copies.map(|path| Offered {
            copy: crate::session::project::LeftCopy {
                path: path.into(),
                work: mark,
            },
            work: WorkMarks::none().continued(mark),
            kept_at: now,
        });
        let moment = when(now, now);
        assert!(moment.starts_with("today at "), "{moment}");
        let newest = format!("\u{201c}Trip 2\u{201d}, {moment}");
        assert_eq!(
            kept_copy_text(&copies[..1], Missed::default(), now),
            format!("{newest}.")
        );
        for (silent, words) in [(1, "in one more folder"), (3, "in 3 more folders")] {
            let text = kept_copy_text(&copies[..1], Missed { silent, unread: 0 }, now);
            assert!(text.starts_with(&newest) && text.contains(words), "{text}");
        }
        assert_eq!(
            kept_copy_text(&copies[..2], Missed::default(), now),
            format!("{newest}, is the latest. One older copy is in the folder.")
        );
        assert_eq!(
            kept_copy_text(&copies, Missed::default(), now),
            format!("{newest}, is the latest. 2 older copies are in the folder.")
        );
    }
}
