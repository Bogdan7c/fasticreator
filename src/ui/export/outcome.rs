//! Чем кончились видео, о которых человек ещё не узнал.
//!
//! Строка внизу окна одна и живёт несколько секунд, а видео кончаются по одному и пока окно свёрнуто: успех последнего закрыл бы собой срыв первого. Поэтому итоги складывают и рассказывают обо
//! всех сразу, пока человек не увидит строку каждого в списке видео.
use super::unimproved_text;
use crate::{
    export::{ExportJobId, ExportNews, LateCancel},
    ui::notices,
};

#[derive(Debug, Default)]
pub struct ExportsReport {
    news: Vec<(ExportJobId, ExportNews)>,
    /// Сколько строк забыли раньше, чем их увидели.
    forgotten: usize,
}

/// Строка внизу окна и подробность, которая в неё не поместилась.
#[derive(Debug, PartialEq, Eq)]
pub struct Told {
    pub line: String,
    pub detail: Option<String>,
}

impl ExportsReport {
    pub fn add(&mut self, export: ExportJobId, news: ExportNews) {
        // Строку повторили: прежний её итог уже ничего не значит.
        self.saw(export);
        match news {
            ExportNews::Forgotten => self.forgotten += 1,
            news => self.news.push((export, news)),
        }
    }

    /// Человек увидел, чем кончилось это видео.
    pub fn saw(&mut self, export: ExportJobId) {
        self.news.retain(|(own, _)| *own != export);
    }

    /// Человек видел сам список. Забытых строк в нём нет, и больше о них узнать неоткуда.
    pub fn saw_the_list(&mut self) {
        self.forgotten = 0;
    }

    /// Ждать ли человека. Об одном готовом видео хватит и мелькнувшей строки, а о срыве и об итоге серии он должен узнать, когда бы ни вернулся.
    pub fn waits_for_person(&self) -> bool {
        // Срыв и опоздавшую отмену человек должен увидеть: во втором случае прежний файл мог уже пропасть.
        let is_grave = |(_, news): &(_, ExportNews)| match news {
            ExportNews::Failed { .. } => true,
            ExportNews::Finished { late_cancel, .. } => *late_cancel != LateCancel::NotAsked,
            ExportNews::Forgotten => false,
        };
        self.forgotten > 0 || self.news.len() > 1 || self.news.iter().any(is_grave)
    }

    /// `None` — рассказывать не о чем.
    pub fn told(&self) -> Option<Told> {
        let forgotten = match self.forgotten {
            0 => return self.told_of_rows(),
            1 => "1 more video was not exported and is no longer in the list.".to_owned(),
            count => {
                format!("{count} more videos were not exported and are no longer in the list.")
            }
        };
        let Some(Told { line, detail }) = self.told_of_rows() else {
            return Some(Told {
                line: forgotten,
                detail: None,
            });
        };
        Some(Told {
            line: format!("{}. {forgotten}", line.trim_end_matches('.')),
            detail: detail.map(|own| format!("{own}\n{forgotten}")),
        })
    }

    /// О видео, у которых есть имя.
    fn told_of_rows(&self) -> Option<Told> {
        let (mut ready, mut failed, mut unimproved) = (Vec::new(), Vec::new(), Vec::new());
        let mut late = Vec::new();
        for (_, news) in &self.news {
            match news {
                ExportNews::Finished {
                    file,
                    unimproved: left,
                    late_cancel,
                } => {
                    late.extend(late_cancel_of(file, *late_cancel));
                    ready.push(file.as_str());
                    unimproved.extend_from_slice(left);
                }
                ExportNews::Failed { file, reason } => {
                    failed.push((file.as_str(), notices::helper_failure_text(reason)));
                }
                // Считают их отдельно: имён у них уже нет.
                ExportNews::Forgotten => {}
            }
        }
        let late =
            (!late.is_empty()).then(|| format!("The cancel came too late: {}.", late.join(", ")));
        let left = unimproved_text(&unimproved);
        let with_left = |text: String| match &left {
            Some(left) => format!("{text}. {left}"),
            None => text,
        };
        let short = |line| Told { line, detail: None };
        match (ready.as_slice(), failed.as_slice()) {
            ([], []) => None,
            ([file], []) => {
                let text = late.unwrap_or_else(|| format!("Exported {file}"));
                Some(short(with_left(text.trim_end_matches('.').to_owned())))
            }
            ([], [(file, reason)]) => Some(short(format!("Export of {file} failed. {reason}"))),
            (ready, failed) => {
                let all = ready.len() + failed.len();
                let count = if failed.is_empty() {
                    format!("Exported {all} videos")
                } else {
                    format!("Exported {} of {all} videos", ready.len())
                };
                let failed = failed
                    .iter()
                    .map(|(file, reason)| format!("{file}: {reason}"));
                let failed: Vec<String> = failed.collect();
                // Причина кончается своей точкой, а счёт и имена без неё.
                let count = with_left(count);
                let count = count.trim_end_matches('.');
                let mut line = if failed.is_empty() {
                    count.to_owned()
                } else {
                    format!("{count}. {}", failed.join(" "))
                };
                if failed.is_empty() && left.is_some() {
                    line.push('.');
                }
                let mut detail = failed;
                if !ready.is_empty() {
                    detail.push(format!("Exported: {}", ready.join(", ")));
                }
                if let Some(late) = late {
                    line = format!("{}. {late}", line.trim_end_matches('.'));
                    detail.push(late);
                }
                Some(Told {
                    line,
                    detail: Some(detail.join("\n")),
                })
            }
        }
    }
}

/// Чем обернулась опоздавшая отмена одного файла. `None` — отмены не было.
pub(super) fn late_cancel_of(file: &str, late_cancel: LateCancel) -> Option<String> {
    match late_cancel {
        LateCancel::NotAsked => None,
        LateCancel::Written => Some(format!("{file} was already saved")),
        LateCancel::Replaced => Some(format!("{file} was already replaced")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(news: impl IntoIterator<Item = ExportNews>) -> ExportsReport {
        let mut report = ExportsReport::default();
        for (number, own) in news.into_iter().enumerate() {
            report.add(ExportJobId::of_tests(number as u64), own);
        }
        report
    }

    fn ready(file: &str) -> ExportNews {
        ExportNews::Finished {
            file: file.to_owned(),
            unimproved: Vec::new(),
            late_cancel: LateCancel::NotAsked,
        }
    }

    fn failed(file: &str) -> ExportNews {
        ExportNews::Failed {
            file: file.to_owned(),
            reason: "The disk is full.".to_owned().into(),
        }
    }

    #[test]
    fn every_video_of_a_series_is_told_by_name() {
        assert_eq!(report([]).told(), None);
        let one = report([ready("a.mp4")]);
        assert_eq!(one.told().unwrap().line, "Exported a.mp4");
        assert!(!one.waits_for_person());
        let broken = report([failed("a.mp4")]);
        assert_eq!(
            broken.told().unwrap().line,
            "Export of a.mp4 failed. The disk is full."
        );
        assert!(broken.waits_for_person());
        let all = report([ready("a.mp4"), ready("b.mp4")]);
        assert_eq!(all.told().unwrap().line, "Exported 2 videos");
        assert!(all.waits_for_person());
        let mixed = report([failed("a.mp4"), ready("b.mp4"), failed("c.mp4")]);
        let told = mixed.told().unwrap();
        assert_eq!(
            told.line,
            "Exported 1 of 3 videos. a.mp4: The disk is full. c.mp4: The disk is full."
        );
        assert_eq!(
            told.detail.unwrap(),
            "a.mp4: The disk is full.\nc.mp4: The disk is full.\nExported: b.mp4"
        );
    }
    /// Отменили, а файл уже на месте: это говорят словами и ждут, пока человек увидит.
    #[test]
    fn a_cancel_that_came_too_late_is_told_and_waits() {
        let late = |file: &str, late_cancel| ExportNews::Finished {
            file: file.to_owned(),
            unimproved: Vec::new(),
            late_cancel,
        };
        let one = report([late("a.mp4", LateCancel::Replaced)]);
        assert_eq!(
            one.told().unwrap().line,
            "The cancel came too late: a.mp4 was already replaced"
        );
        assert!(one.waits_for_person());
        let two = report([late("a.mp4", LateCancel::Written), ready("b.mp4")]);
        assert_eq!(
            two.told().unwrap().line,
            "Exported 2 videos. The cancel came too late: a.mp4 was already saved."
        );
    }

    /// Увиденное из отчёта уходит, а остальное ждёт дальше.
    #[test]
    fn only_what_was_seen_is_forgotten() {
        let mut both = report([failed("a.mp4"), failed("b.mp4")]);
        both.saw(ExportJobId::of_tests(0));
        assert_eq!(
            both.told().unwrap().line,
            "Export of b.mp4 failed. The disk is full."
        );
        // Повторили, и теперь оно вышло.
        both.add(ExportJobId::of_tests(1), ready("b.mp4"));
        assert_eq!(both.told().unwrap().line, "Exported b.mp4");
        assert!(!both.waits_for_person());
    }
    /// Строк набралось столько, что часть забыли раньше, чем их увидели. Итог говорит сколько и ждёт человека: в списке их больше нет, и повторить их можно только заново.
    #[test]
    fn rows_forgotten_unseen_are_counted() {
        let mut long = report([failed("a.mp4"), failed("b.mp4"), failed("c.mp4")]);
        for number in 0..2 {
            long.add(ExportJobId::of_tests(number), ExportNews::Forgotten);
        }
        let told = long.told().unwrap();
        assert_eq!(
            told.line,
            "Export of c.mp4 failed. The disk is full. 2 more videos were not exported and are no longer in the list."
        );
        assert!(long.waits_for_person());
        // Список открыли: больше о них там ничего не увидеть.
        long.saw_the_list();
        long.saw(ExportJobId::of_tests(2));
        assert_eq!(long.told(), None);
        assert!(!long.waits_for_person());
    }
}
