//! Чем кончились видео, о которых человек ещё не узнал.
//!
//! Строка внизу окна одна и живёт несколько секунд, а видео кончаются по одному и пока окно свёрнуто: успех последнего закрыл бы собой срыв первого. Поэтому итоги складывают и рассказывают обо
//! всех сразу, пока человек не откроет список видео.
use super::unimproved_text;
use crate::{
    export::{ExportNews, Unimproved},
    ui::notices,
};

#[derive(Debug, Default)]
pub struct ExportsReport {
    ready: Vec<String>,
    /// Имя файла и почему он не вышел.
    failed: Vec<(String, String)>,
    /// Клипы, которым не досталось улучшения, во всех готовых видео.
    unimproved: Vec<Unimproved>,
}

/// Строка внизу окна и подробность, которая в неё не поместилась.
#[derive(Debug, PartialEq, Eq)]
pub struct Told {
    pub line: String,
    pub detail: Option<String>,
}

impl ExportsReport {
    pub fn add(&mut self, news: ExportNews) {
        match news {
            ExportNews::Finished { file, unimproved } => {
                self.ready.push(file);
                self.unimproved.extend(unimproved);
            }
            ExportNews::Failed { file, reason } => {
                let reason = notices::helper_failure_text(&reason);
                self.failed.push((file, reason));
            }
        }
    }

    /// Ждать ли человека. Об одном готовом видео хватит и мелькнувшей строки, а о срыве и об итоге серии он должен узнать, когда бы ни вернулся.
    pub fn waits_for_person(&self) -> bool {
        !self.failed.is_empty() || self.ready.len() > 1
    }

    /// `None` — рассказывать не о чем.
    pub fn told(&self) -> Option<Told> {
        let left = unimproved_text(&self.unimproved);
        let with_left = |text: String| match &left {
            Some(left) => format!("{text}. {left}"),
            None => text,
        };
        let short = |line| Told { line, detail: None };
        match (self.ready.as_slice(), self.failed.as_slice()) {
            ([], []) => None,
            ([file], []) => Some(short(with_left(format!("Exported {file}")))),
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
                Some(Told {
                    line,
                    detail: Some(detail.join("\n")),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(news: impl IntoIterator<Item = ExportNews>) -> ExportsReport {
        let mut report = ExportsReport::default();
        news.into_iter().for_each(|own| report.add(own));
        report
    }

    fn ready(file: &str) -> ExportNews {
        ExportNews::Finished {
            file: file.to_owned(),
            unimproved: Vec::new(),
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
}
