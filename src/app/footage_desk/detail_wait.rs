//! Сколько ждать прибавления деталей: выбранным качеством и другим. Точная сеть считает минутами и часами, и узнать
//! об этом надо до того, как её включили.
use super::EditorApp;
use crate::{
    engine::ahead::footage::detail_effort,
    session::services::ahead::{making::effort_of, pieces::Piece},
    state::enhance::DetailWaits,
};
use media_engine::detail::{DetailLook, DetailQuality};

impl EditorApp {
    /// Сколько ещё прибавлять детали выделенному клипу. Недостающие куски считает план, а здесь лишь умножают.
    pub(super) fn detail_waits(&self) -> DetailWaits {
        let known = self.known_ahead();
        let plan = known.footage.plan();
        let clip = self.selected_clip();
        let Some((part, left)) = clip.and_then(|clip| plan.detail_of(clip.value())) else {
            return DetailWaits::default();
        };
        let document = self.controller.document();
        let running = known.preparing.running();
        // Первый же кусок говорит о скорости ещё до того, как кончится.
        if let Some(running) = &running
            && let (Some(timing), Some(effort)) =
                (running.timing, effort_of(&running.piece, document))
        {
            known.detail_pace.guess(effort, timing);
        }
        let wait = |place: usize| {
            let look = DetailLook {
                quality: DetailQuality::ALL[place],
                ..part.look
            };
            let effort = detail_effort(document, &part.source, look)?;
            // Сделанную часть начатого куска ждать уже не надо.
            let own = running.as_ref();
            let own = own.filter(|running| makes_quality(&running.piece, look.quality));
            let done = own.map_or(0.0, |running| f64::from(running.progress));
            let parts = (f64::from(left[place]) - done).max(0.0);
            known.detail_pace.wait(effort, parts)
        };
        DetailWaits {
            fast: wait(0),
            best: wait(1),
        }
    }
}

fn makes_quality(piece: &Piece, quality: DetailQuality) -> bool {
    piece
        .detail_look()
        .is_some_and(|look| look.quality == quality)
}
