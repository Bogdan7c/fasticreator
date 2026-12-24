//! Что сказать под настройкой клипа, пока его кадры ещё не готовы.
use super::{EditorApp, Job, Outlook};
use crate::{model::ids::ClipId, state::prepared::PreparedView};
use std::path::{Path, PathBuf};

impl EditorApp {
    /// Как идут дела с плавными кадрами выделенного клипа.
    pub(super) fn selected_smooth(&self, hopeless: &[PathBuf], outlook: Outlook) -> PreparedView {
        let state = self
            .selected_clip()
            .and_then(|clip| self.smooth.state_of(clip));
        self.prepared(state, hopeless, outlook, |job| match job {
            Job::Smooth(part, _) => Some((&part.source, part.frames.len())),
            _ => None,
        })
    }

    /// И с его чистым материалом.
    pub(super) fn selected_clean(&self, hopeless: &[PathBuf], outlook: Outlook) -> PreparedView {
        let state = self
            .selected_clip()
            .and_then(|clip| self.clean.state_of(clip));
        self.prepared(state, hopeless, outlook, |job| match job {
            Job::Clean(part, _) => Some((&part.source, 1)),
            _ => None,
        })
    }

    /// И с материалом, которому прибавляют детали.
    pub(super) fn selected_detail(&self, hopeless: &[PathBuf], outlook: Outlook) -> PreparedView {
        let state = self
            .selected_clip()
            .and_then(|clip| self.detail.state_of(clip));
        self.prepared(state, hopeless, outlook, |job| match job {
            Job::Detail(part, _) => Some((&part.source, 1)),
            _ => None,
        })
    }

    pub(super) fn selected_clip(&self) -> Option<ClipId> {
        let selected = self.state.selection();
        let subject = self.controller.document().sole_subject(selected.clips());
        subject.map(|clip| clip.id())
    }

    /// `state` — файл клипа, готовая доля и сколько всего ему нужно; `own` говорит, над каким файлом идёт работа и
    /// какая часть этого числа в ней.
    fn prepared(
        &self,
        state: Option<(&Path, f32, usize)>,
        hopeless: &[PathBuf],
        outlook: Outlook,
        own: fn(&Job) -> Option<(&PathBuf, usize)>,
    ) -> PreparedView {
        let Some((source, share, count)) = state.filter(|(_, share, _)| *share < 1.0) else {
            return PreparedView::Settled;
        };
        if hopeless.iter().any(|file| file == source) {
            return PreparedView::Failed;
        }
        let running = self.cache_desk.running.as_ref();
        if !outlook.in_background && running.is_none() {
            return PreparedView::OnExport;
        }
        let working = running.and_then(|running| {
            let (file, size) = own(&running.job)?;
            (file == source).then_some(running.progress * size as f32 / count.max(1) as f32)
        });
        PreparedView::Working((share + working.unwrap_or(0.0)).min(1.0))
    }
}
