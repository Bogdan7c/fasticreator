//! Ответы человека о работе, которой нет в файле проекта: показали ему копию, отказался он от работы или сохранил её, а копию убрать не вышло.
//!
//! Ответ относится ко всей работе до своего места: к старшим копиям той же работы тоже, в какой бы папке они ни лежали. Поэтому живёт он отдельно от копий, в личной папке
//! программы. Папку копии могли закрыть, диск — вынуть, а решение уже есть.
//!
//! Каждый ответ — свой маленький файл. Две программы друг друга не ждут и чужого не затирают, а испорченный файл стоит одного лишнего вопроса. Пути в нём нет.
use super::SafePlaces;
use crate::{
    project_file::{WorkMark, WorkMarks},
    saving::KeepsDiscarded,
    terminal::say,
};
use document::atomic_file::replace_private;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Чем кончаются имена ответов.
const ANSWER: &str = ".answer";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in super::super) enum Decided {
    /// Копию показали в папке: человек знает, где она, и распорядится ею сам.
    Shown,
    /// Работа больше не нужна: от неё отказались, или она уже в файле. Копия полежит, пока не выйдет срок: вдруг человек передумает.
    Settled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Answer {
    /// Вся работа, о которой решили.
    about: WorkMarks,
    decided: Decided,
    /// Когда решили, в секундах с 1970 года.
    at: u64,
    /// С каких пор известно, что срок вышел. Часы могли и перевести, поэтому сразу никого не убирают.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overdue_since: Option<u64>,
}

fn seconds(time: SystemTime) -> u64 {
    // Часы, которые стоят до 1970 года, врут: считают, что он только начался.
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Answer {
    /// Касается ли он этой работы.
    pub fn covers(&self, work: &WorkMarks) -> bool {
        self.about.cover_all(work)
    }

    /// Пора ли убирать то, о чём он.
    fn is_over(&self, now: u64, keeps: KeepsDiscarded) -> bool {
        let waits = |since: u64, span: Duration| {
            now.checked_sub(since)
                .is_some_and(|passed| passed > span.as_secs())
        };
        self.decided == Decided::Settled
            && waits(self.at, keeps.for_at_least)
            && self
                .overdue_since
                .is_some_and(|since| waits(since, keeps.then_waits))
    }

    /// Он же после взгляда на часы. `None` — всё сказано верно и так.
    fn looked_at(&self, now: u64, keeps: KeepsDiscarded) -> Option<Self> {
        if self.decided != Decided::Settled {
            return None;
        }
        // Решили «завтра» — значит, часы с тех пор вернули: срок считают заново.
        let at = self.at.min(now);
        let is_overdue = now - at > keeps.for_at_least.as_secs();
        let known = self.overdue_since.filter(|since| *since <= now);
        let overdue_since = is_overdue.then(|| known.unwrap_or(now));
        let fresh = Self {
            at,
            overdue_since,
            ..self.clone()
        };
        (fresh != *self).then_some(fresh)
    }
}

/// Имя называет место работы, и второй ответ о том же ложится поверх первого.
fn name_of(mark: &WorkMark) -> String {
    format!(".{mark}{ANSWER}")
}

/// Ответы, которые лежат в одной папке.
#[derive(Debug, Default)]
pub(super) struct Answers {
    pub known: Vec<(PathBuf, Answer)>,
    /// Испорченные: что в них было сказано, уже не узнать никому.
    damaged: Vec<PathBuf>,
    /// Не прочлась папка или какой-то ответ в ней.
    is_partial: bool,
}

impl Answers {
    /// Известно ли всё, что здесь сказано. Спросить лишний раз можно и не зная, а прятать и убирать копию — нет.
    fn are_whole(&self) -> bool {
        !self.is_partial && self.damaged.is_empty()
    }
}

pub(super) fn answers_in(folder: &Path) -> Answers {
    let mut answers = Answers::default();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            answers.is_partial = error.kind() != ErrorKind::NotFound;
            return answers;
        }
    };
    for entry in entries {
        let Ok(path) = entry.map(|entry| entry.path()) else {
            answers.is_partial = true;
            continue;
        };
        if !path.to_str().is_some_and(|name| name.ends_with(ANSWER)) {
            continue;
        }
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(answer) => answers.known.push((path, answer)),
                Err(_) => answers.damaged.push(path),
            },
            // Его только что убрали.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => answers.is_partial = true,
        }
    }
    answers
}

/// Сверяет ответы этой папки с часами и отмечает, с каких пор вышел их срок. Испорченный ответ не скажет уже ничего, а уборке мешал бы всегда: о копии просто спросят ещё раз.
pub(super) fn look_at_the_clock(folder: &Path, now: SystemTime, keeps: KeepsDiscarded) {
    let answers = answers_in(folder);
    for path in &answers.damaged {
        say(format_args!(
            "A damaged answer about a kept copy is forgotten: it will be asked about again"
        ));
        if let Err(error) = fs::remove_file(path) {
            say(format_args!("It stays: {error}"));
        }
    }
    for (path, answer) in answers.known {
        if let Some(fresh) = answer.looked_at(seconds(now), keeps) {
            write(&path, &fresh);
        }
    }
}

fn write(path: &Path, answer: &Answer) -> bool {
    let bytes = serde_json::to_vec(answer);
    bytes.is_ok_and(|bytes| replace_private(path, &bytes).is_ok())
}

impl SafePlaces {
    /// Запоминает ответ в первом личном месте, которое примет. Не приняло ни одно — спросят ещё раз.
    pub(in super::super) fn remembers(&self, about: &WorkMarks, decided: Decided) {
        let Some(mark) = about.own() else {
            return;
        };
        let answer = Answer {
            about: about.clone(),
            decided,
            at: seconds(self.now()),
            overdue_since: None,
        };
        let is_noted = self.known().any(|place| {
            #[cfg(test)]
            let _ = self.disk.comes_to(super::Step::Answer, &place.folder);
            place.prepare().is_ok() && write(&place.folder.join(name_of(&mark)), &answer)
        });
        if !is_noted {
            say(format_args!(
                "An answer about a kept copy was not written: it will be asked about again"
            ));
        }
    }

    /// Решили ли уже что-нибудь об этой работе. Спрашивает диск. Ответ не прочёлся — говорит «нет»: лишний вопрос лучше молчания.
    pub(in super::super) fn is_answered(&self, work: &WorkMarks) -> bool {
        self.answers().0.iter().any(|answer| answer.covers(work))
    }

    /// Точно ли об этой работе ещё не решили: тогда копию с нею предложат. Какой-то ответ не прочёлся — точно не узнать.
    pub(in super::super) fn is_unanswered(&self, work: &WorkMarks) -> bool {
        let (answers, are_whole) = self.answers();
        are_whole && !answers.iter().any(|answer| answer.covers(work))
    }

    /// Работа снова лежит только в копии, и прежние ответы о ней больше не верны.
    pub(in super::super) fn forgets_answers_about(&self, work: &WorkMarks) {
        for (path, answer) in self
            .known()
            .flat_map(|place| answers_in(&place.folder).known)
        {
            if answer.covers(work)
                && let Err(error) = fs::remove_file(path)
            {
                say(format_args!("An answer about a kept copy stays: {error}"));
            }
        }
    }

    /// Все ответы и все ли прочлись.
    fn answers(&self) -> (Vec<Answer>, bool) {
        let (mut all, mut are_whole) = (Vec::new(), true);
        for place in self.known() {
            let here = answers_in(&place.folder);
            are_whole &= here.are_whole();
            all.extend(here.known.into_iter().map(|(_, answer)| answer));
        }
        (all, are_whole)
    }

    /// Вышел ли срок этой работы по одному из ответов. Если хоть один о ней говорит «показали», распоряжается ею человек. А не прочёлся хоть один, сказано это могло быть в нём.
    pub(super) fn has_expired(&self, work: &WorkMarks) -> bool {
        let now = seconds(self.now());
        let (answers, are_whole) = self.answers();
        let about_it = answers.into_iter().filter(|answer| answer.covers(work));
        let about_it: Vec<_> = about_it.collect();
        are_whole
            && !about_it
                .iter()
                .any(|answer| answer.decided == Decided::Shown)
            && about_it
                .iter()
                .any(|answer| answer.is_over(now, self.keeps_discarded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::identity::ProjectId, project_file::Opening};

    const KEEPS: KeepsDiscarded = KeepsDiscarded {
        for_at_least: Duration::from_secs(100),
        then_waits: Duration::from_secs(10),
    };

    fn work(opening: u128, work: u64) -> WorkMarks {
        WorkMarks::none().continued(WorkMark {
            opening: Opening::new(ProjectId::from_random(opening)),
            work,
            choices: 0,
        })
    }

    fn decided(at: u64) -> Answer {
        Answer {
            about: work(1, 5),
            decided: Decided::Settled,
            at,
            overdue_since: None,
        }
    }

    /// Запуск в этот миг: сперва смотрят, не пора ли убирать, потом сверяют часы.
    fn launch(answer: &mut Answer, now: u64) -> bool {
        let is_over = answer.is_over(now, KEEPS);
        if let Some(fresh) = answer.looked_at(now, KEEPS) {
            *answer = fresh;
        }
        is_over
    }

    #[test]
    fn an_answer_covers_the_older_work_and_nothing_newer() {
        let answer = decided(0);
        assert!(answer.covers(&work(1, 5)) && answer.covers(&work(1, 2)));
        assert!(!answer.covers(&work(1, 6)) && !answer.covers(&work(2, 1)));
        assert!(!answer.covers(&WorkMarks::none()));
    }

    /// Срок вышел — ждут ещё, и только потом убирают.
    #[test]
    fn what_is_overdue_waits_a_little_more() {
        let mut answer = decided(1000);
        assert!(!launch(&mut answer, 1100), "ещё рано");
        assert_eq!(answer.overdue_since, None);
        assert!(!launch(&mut answer, 1101));
        assert!(!launch(&mut answer, 1111));
        assert!(launch(&mut answer, 1112));
    }

    /// Часы ушли вперёд и вернулись: срок снова не вышел, и прежнее «вышел» забыто.
    #[test]
    fn a_clock_that_came_back_starts_the_wait_again() {
        let mut answer = decided(1000);
        assert!(!launch(&mut answer, 5000));
        assert!(!launch(&mut answer, 1001));
        assert_eq!(answer.overdue_since, None);
        assert!(!launch(&mut answer, 5000), "ждут заново");
    }

    /// Ответили, когда часы стояли на год вперёд. Срок считают с того мига, как их вернули, а не через год.
    #[test]
    fn an_answer_from_the_future_is_counted_from_now() {
        let mut answer = decided(900_000);
        assert!(!launch(&mut answer, 1000));
        assert_eq!(answer.at, 1000);
        assert!(!launch(&mut answer, 1200) && launch(&mut answer, 1300));
    }

    /// Показанное человеку не убирают никогда.
    #[test]
    fn what_was_shown_never_expires() {
        let mut answer = Answer {
            decided: Decided::Shown,
            ..decided(0)
        };
        assert!(!launch(&mut answer, 1_000_000) && !launch(&mut answer, 2_000_000));
    }
}
