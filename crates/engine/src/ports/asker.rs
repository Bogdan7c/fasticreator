//! Кто просит кадр. По этому чёрный ящик решает, снимать ли такой кадр изнутри, и потом отличает его от того, что видел человек.
use crate::black_box::{FrameClient, Witness};
use media_engine::{
    Gpu,
    snaps::{FrameSnaps, SnapOrder},
};
use protocol::{ClientId, VariantId};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Asker(Option<(Witness, FrameClient)>);

impl Asker {
    pub fn new(witness: Witness, client: ClientId, variant: VariantId) -> Self {
        Self(Some((witness, FrameClient { client, variant })))
    }

    /// Кадр нужен самому счёту и никому не показан: снимать его ни для кого не надо.
    pub const fn nobody() -> Self {
        Self(None)
    }

    /// Чем рисуют: это попадёт в отчёт о происшествии.
    pub fn describe_card(&self, card: &Gpu) {
        if let Some((witness, _)) = &self.0 {
            witness.describe_card(card);
        }
    }

    /// Что снять в этом кадре. `None` — съёмки, которой он нужен, нет.
    pub fn order(&self) -> Option<Arc<SnapOrder>> {
        let (witness, asked) = self.0.as_ref()?;
        witness.captures().order_for(*asked)
    }

    /// Кадр нарисован. Снимки уходят в чёрный ящик, и просивший их не ждёт.
    pub fn got(&self, snaps: Option<Arc<FrameSnaps>>) {
        if let Some((witness, asked)) = &self.0 {
            witness.captures().client_got(snaps, *asked);
        }
    }
}
