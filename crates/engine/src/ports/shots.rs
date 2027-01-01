//! Цвет одного плана числами: клип со своими правками, но без слоёв коррекции над ним.
//!
//! По этим числам подгоняют цвет под образец. Кадр рисует тот же мастер, что и для программ, и остаётся он в видеопамяти: на процессор возвращаются счётчики ступеней яркости,
//! одни и те же и для маленького кадра, и для большого.
use super::{
    frames::{ColourNotes, FrameCraft, FrameOrder, standing_at},
    input,
    studio::go_on,
    workshop::Kit,
};
use crate::{
    frame_look::FrameLook,
    model::{
        ids::{ClipId, EffectId},
        project::Place,
        time::Time,
    },
    timeline::to_media_time,
};
use kernel::Frozen;
use media_engine::scopes::Tones;
use protocol::Refusal;
use std::sync::atomic::AtomicBool;

/// Какой план измерить.
pub struct ShotAsk<'a> {
    pub frozen: &'a Frozen,
    /// В каком монтаже он стоит.
    pub place: Place,
    pub clip: ClipId,
    pub at: Time,
    /// Правка клипа, до которой на него смотрят: её саму собираются заменить. `None` — клип со всеми своими правками.
    pub before: Option<EffectId>,
}

/// Что вышло.
pub struct ShotTones {
    pub tones: Tones,
    /// Чего кадру не хватило, теми же именами, что в `lacking` ресурсов.
    pub lacking: Vec<String>,
}

/// Рисует планы и меряет их. Второй план того же монтажа обходится дешевле первого, поэтому держат его, пока идёт работа, и не дольше: внутри открытые файлы.
pub struct ShotPainter(FrameCraft);

impl Default for ShotPainter {
    fn default() -> Self {
        Self(FrameCraft::new())
    }
}

impl ShotPainter {
    /// Ждёт видеокарту. `stop` поднимают, когда ответа больше не ждут.
    pub fn tones(
        &mut self,
        ask: &ShotAsk<'_>,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<ShotTones, Refusal> {
        let seen = standing_at(&ask.frozen.document, ask.place)?;
        let look = FrameLook::shot_itself(&seen, ask.clip, ask.before);
        let order = FrameOrder::for_counting((ask.frozen, ask.place), to_media_time(ask.at), look);
        let drawn = self.0.draw(order, ColourNotes::Skip, kit, stop)?;
        go_on(stop)?;
        let counted = self.0.scopes(kit).tones(&drawn.frame.texture);
        let tones = counted.and_then(|pending| pending.wait());
        Ok(ShotTones {
            tones: tones.map_err(|error| input::engine_failed(&error))?,
            lacking: drawn.facts.lacking.names(),
        })
    }
}
