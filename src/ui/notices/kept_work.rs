//! Слова о работе, которой не место в своём файле.
use crate::{
    refusal_words::not_kept_text,
    session::{
        project::{Doubt, Lost, NotSafe, Offered},
        services::media::unfinished::FoundVoice,
    },
    ui::when::when,
};
use media_engine::recording::is_unfinished_name;
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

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

/// То же, а файл не ответил.
pub const RESCUED_MAY_BE_OLDER_HINT: &str = "The file it came from does not answer and may be newer than this copy, so it gets a name of its own \
     until you save it.";

/// Имя спасённой работы, под прежним именем которой лежит работа поновее.
pub fn rescued_name(name: &str) -> String {
    format!("{name} (recovered)")
}

pub const HOMELESS_TITLE: &str = "Your work could not be saved anywhere.";
pub const ONLY_FOR_NOW_TITLE: &str = "Your work is kept only until the computer restarts.";

pub const ONLY_BY_HAND_TITLE: &str = "The editor will not find your work next time.";
pub const SILENT_DISK_TITLE: &str = "The disk of this project does not answer.";

pub const LOST_TITLE: &str = "Some work could not be saved last time.";
pub const LOST_SEEN: &str = "OK";

/// Одна запись оборвалась на полуслове, а другая цела, только в сохранённый проект не попала: назвать вторую оборванной значило бы напугать зря.
pub fn unfinished_voices_title(found: &[FoundVoice]) -> &'static str {
    match cut_off_among(found) {
        0 => "A voice recording is not in any saved project.",
        cut_off if cut_off == found.len() => "A voice recording was cut off.",
        _ => "Some voice recordings were left behind.",
    }
}

/// Сколько из них не дописали: имя у таких рабочее.
fn cut_off_among(found: &[FoundVoice]) -> usize {
    let cut_off = found
        .iter()
        .filter(|own| is_unfinished_name(Path::new(&own.file)));
    cut_off.count()
}
pub const RESTORE_VOICES: &str = "Restore";
pub const VOICE_NOT_RESTORED: &str =
    "The recording could not be restored. Its file is still in place.";

pub const VOICE_STAYS_WITH_ITS_PROJECT: &str = "The voice recording was for the project you closed, so it was not added here. Open that project and it will be offered again.";

pub const DISCARD_VOICES: &str = "Remove\u{2026}";
pub const UNWANTED_VOICES_TITLE: &str = "Move to the trash?";
pub const VOICES_TO_TRASH: &str = "Move to trash";
pub const VOICE_IN_TRASH: &str = "The recording is in the trash.";
pub const ANOTHER_VOICE_IN_PLACE: &str =
    "Another recording is in its place now. It was left as it is.";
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
    let is_cut_off = cut_off_among(found) == found.len();
    let (one_is, many_are, rest) = match is_cut_off {
        true => (
            "was not saved to the end",
            "were not saved to the end",
            "Everything said until then",
        ),
        false => (
            "did not get into a saved project",
            "did not get into a saved project",
            "Everything that was said",
        ),
    };
    let what = match &lengths_of(found)[..] {
        [one] => format!("{one} of sound {one_is}."),
        many => format!("{} recordings {many_are}: {}.", many.len(), many.join(", ")),
    };
    format!("{what} {rest} can be restored and added to the library of this project.")
}

/// Ввоз ещё впереди: сорвётся он — скажет карточка файла.
pub fn voice_restored(file: &Path) -> String {
    let name = file.file_stem().unwrap_or(file.as_os_str());
    format!(
        "{} is restored and is being added to the library.",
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

/// Почему окно не закрылось само, хотя его просили.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldsTheWindow {
    /// Работе не нашлось надёжного места.
    NoPlace(NotSafe),
    /// Диск под файлом молчит, а работа лежит копией.
    SilentDisk { file: PathBuf, copy: PathBuf },
}

impl HoldsTheWindow {
    /// Диск под файлом молчит. `kept` — где работа лежит вместо него.
    pub fn silent(file: PathBuf, kept: Result<PathBuf, NotSafe>) -> Self {
        match kept {
            Ok(copy) => Self::SilentDisk { file, copy },
            Err(why) => Self::NoPlace(why),
        }
    }

    /// Копия, в которой работа лежит, что бы человек ни ответил.
    pub fn copy(&self) -> Option<&Path> {
        match self {
            Self::SilentDisk { copy, .. }
            | Self::NoPlace(NotSafe::UntilRestart { copy, .. } | NotSafe::OnlyByHand { copy }) => {
                Some(copy)
            }
            Self::NoPlace(NotSafe::Nowhere(_)) => None,
        }
    }
}

/// Вопрос о работе, с которой окно не закрылось само.
#[derive(Debug)]
pub struct HomelessWords {
    pub title: &'static str,
    pub text: String,
    /// Кнопка, после которой окно закроется как есть.
    pub close: &'static str,
}

/// Почему не вышло, говорят до того, как человек выберет место.
pub fn homeless_words(held: &HoldsTheWindow) -> HomelessWords {
    let why = match held {
        HoldsTheWindow::NoPlace(why) => why,
        HoldsTheWindow::SilentDisk { file, copy } => {
            return HomelessWords {
                title: SILENT_DISK_TITLE,
                text: format!(
                    "{} could not be saved. Your work is kept in {} and will be offered next time. Save the project somewhere else, or close the editor.",
                    file.display(),
                    copy.display()
                ),
                close: "Close",
            };
        }
    };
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
        NotSafe::OnlyByHand { copy } => HomelessWords {
            title: ONLY_BY_HAND_TITLE,
            text: format!(
                "Your work is kept in {}, but no folder of the editor can remember that, so it will not be offered next time. Open it from there yourself, or save the project now.",
                copy.display()
            ),
            close: "Close anyway",
        },
    }
}

/// Диск под файлом молчит, а работа лежит в стороне.
pub fn silent_disk_text(file: &Path, kept: Result<&PathBuf, &NotSafe>) -> String {
    let name = file.file_stem().unwrap_or(file.as_os_str()).display();
    let silent = format!("The disk under \u{201c}{name}\u{201d} does not answer.");
    match kept {
        Ok(_) | Err(NotSafe::OnlyByHand { .. }) => format!(
            "{silent} Your work is kept as a copy. You can save the project somewhere else."
        ),
        Err(why) => format!("{silent} {}", no_safety_copy_text(why)),
    }
}

/// Страховочной копии нет места. Работа пока только в памяти, и человек должен об этом знать.
pub fn no_safety_copy_text(why: &NotSafe) -> String {
    let why = match why {
        NotSafe::Nowhere(why) | NotSafe::UntilRestart { why, .. } => why,
        NotSafe::OnlyByHand { copy } => {
            return format!(
                "A copy of your work is in {}, but no folder of the editor can remember that. After a restart, open it from there, or save the project now.",
                copy.display()
            );
        }
    };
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
/// То же, пока неизвестно, последняя ли это работа.
pub const OPEN_COPY_ANYWAY: &str = "Open anyway";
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
    let doubts = copies.first().map(|newest| doubts_text(&newest.doubt));
    let parts = [Some(found), still, unread].into_iter().flatten();
    let parts: Vec<_> = parts.chain(doubts.into_iter().flatten()).collect();
    parts.join(" ")
}

/// Почему предложенная работа может оказаться не последней или уже не нужной.
fn doubts_text(doubt: &Doubt) -> Vec<String> {
    let files = match &doubt.files[..] {
        [] => None,
        [file] => {
            let name = file.file_stem().unwrap_or(file.as_os_str()).display();
            Some(format!(
                "\u{201c}{name}\u{201d} could not be read: this work may already be saved there."
            ))
        }
        files => Some(format!(
            "{} project files could not be read: this work may already be saved in one of them.",
            files.len()
        )),
    };
    let note = doubt.has_unread_note.then(|| {
        "An earlier note about your work could not be read: you may have saved this elsewhere or chosen not to keep it.".to_owned()
    });
    files.into_iter().chain(note).collect()
}

/// Чего поиск не увидел.
#[derive(Debug, Clone, Copy, Default)]
pub struct Missed {
    /// Места, которые ещё не ответили.
    pub silent: usize,
    /// Места и копии, которые не прочлись.
    pub unread: usize,
}

impl Missed {
    pub const fn is_nothing(self) -> bool {
        self.silent == 0 && self.unread == 0
    }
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

    /// Оборванную запись называют оборванной, а целую — не попавшей в проект. Вместе — ни тем, ни другим.
    #[test]
    fn a_whole_recording_is_not_called_cut_off() {
        let sign = serde_json::from_value(serde_json::json!("")).unwrap();
        let found = |file: &str| FoundVoice {
            file: file.to_owned(),
            sign: Clone::clone(&sign),
            seconds: 61.0,
            written_at: 0,
        };
        let (cut, whole) = (
            found("/x/Voice 1 (unfinished).wav"),
            found("/x/Voice 2.wav"),
        );
        let words = |found: &[FoundVoice]| {
            let text = unfinished_voices_text(found);
            format!("{} {text}", unfinished_voices_title(found))
        };
        let of_cut = words(std::slice::from_ref(&cut));
        assert!(of_cut.contains("was cut off. 1:01 of sound was not saved to the end."));
        let of_whole = words(std::slice::from_ref(&whole));
        assert!(of_whole.contains("not in any saved project. 1:01 of sound did not get into"));
        let of_both = words(&[cut, whole]);
        assert!(!of_both.contains("cut off") && of_both.contains("2 recordings did not get"));
    }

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
            doubt: Doubt::default(),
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
