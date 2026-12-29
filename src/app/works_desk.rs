//! Работы служб в кадре окна: что замечают, когда кончилась чья-нибудь работа, и чем делятся с фоном.
use super::EditorApp;
use crate::session::works::{
    attention::{LookedAt, Sight},
    models::FETCH,
    relink::RELINK,
};
use std::time::Duration;

impl EditorApp {
    /// Раз в кадр, сразу после новостей ядра. Работу мог заказать и не человек: скачала модель чужая программа — она есть и у окна.
    pub(super) fn follow_ended_works(&mut self) {
        for job in self.controller.take_ended_works() {
            match job.kind.as_str() {
                RELINK => self.follow_ended_relink(&job),
                // И остановленное скачивание оставляет на диске часть.
                FETCH => self.look_at_models(),
                _ => {}
            }
        }
        self.follow_relinks();
        self.follow_sound_balance();
    }

    /// Модели общие: появилась нужная одному — пригодится и другим.
    fn look_at_models(&mut self) {
        self.tracking_network.look_at_disk();
        self.look_for_object_networks();
        self.transcript.look_at_models();
    }

    /// Говорит фону, что сейчас на экране: можно ли занимать видеокарту, решает он сам. `now` — время окна в секундах.
    pub(super) fn tell_attention(&self, now: f64) {
        self.engine_ports.tools().attention.watch(Sight {
            at: Duration::try_from_secs_f64(now).unwrap_or_default(),
            version: self.controller.seen_version().number(),
            is_in_hand: self.preview.is_some(),
            is_playing: self.playback.is_running(),
            awaits_frame: self.playback.awaits_frame(),
            looked_at: LookedAt {
                mask: self.state.mask_tool.edited(),
                moment: self.shown_moment(),
            },
        });
    }
}
