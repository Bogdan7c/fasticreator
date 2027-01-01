//! Работы служб в кадре окна: что замечают, когда кончилась чья-нибудь работа, и чем делятся с фоном.
use super::EditorApp;
use crate::{
    session::{
        services::{
            ahead::{
                postponed::{FORGET, ForgetInput, Lack, Stage},
                prepare::PREPARE,
            },
            media::{
                hear::HEAR,
                import::IMPORT,
                pages::{drawings, tables},
                renew::RENEW,
            },
            relink::RELINK,
        },
        works::attention::{LookedAt, Sight},
    },
    state::works::{AwaitedNumber, AwaitedWork, WorkStage},
};
use std::time::Duration;

impl EditorApp {
    /// Модель на диске проверки стала такой, и служба об этом уже узнала.
    #[cfg(test)]
    pub(in crate::app) fn puts_model(&self, model: &str, presence: model_store::Presence) {
        self.fake_models.put(model, presence);
        self.engine_ports.look_at_models();
    }

    /// Раз в кадр, сразу после новостей ядра. Работу мог заказать и не человек.
    pub(super) fn follow_ended_works(&mut self) {
        // Раньше остальных: документ окна здесь догоняет работы, которых человек ждал.
        self.follow_asked_works();
        for done in self.controller.take_done_works() {
            match done.kind.as_str() {
                RELINK => self.follow_done_relink(&done),
                RENEW => self.follow_rewritten_file(&done),
                HEAR => self.follow_heard(&done),
                drawings::REFRESH => self.follow_refreshed_drawing(&done),
                // Таблицей файл становится и при обычном ввозе, в том числе в ветку, которой на экране нет.
                IMPORT | tables::IMPORT | tables::REFRESH => self.follow_read_table(&done),
                _ => {}
            }
        }
        self.follow_hearing();
        self.follow_relinks();
        self.follow_sound_balance();
        self.follow_searches();
        self.show_awaited_works();
    }

    /// Что говорит полоса внизу окна о работах, которых ждёт человек.
    fn show_awaited_works(&mut self) {
        let works = self.engine_ports.works();
        self.state.works = self.controller.awaited_works(works, |client| {
            let connector = self.door.connector_of(client);
            // Программа могла и уйти, а работа её ещё считается.
            connector.map_or_else(|| "another program".to_owned(), |own| own.name)
        });
        self.state.works.extend(self.waiting_ranges());
    }

    /// Отрезки, которым не хватило места или масок. Работы за ними сейчас нет, а просьба жива, и снять её можно тут же.
    fn waiting_ranges(&self) -> Vec<AwaitedWork> {
        let Some(doing) = self.engine_ports.works().doing(PREPARE) else {
            return Vec::new();
        };
        let ranges = self.engine_ports.ahead().postponed.listed().into_iter();
        let ranges = ranges.map(|own| AwaitedWork {
            number: AwaitedNumber::Range(own.number),
            doing,
            stage: match own.stage {
                Stage::Waits(Lack::Room(_)) => WorkStage::LacksRoom,
                Stage::Waits(Lack::Masks(_)) => WorkStage::LacksMasks,
                Stage::Underway(share) => WorkStage::Underway { share },
            },
            counted: None,
            // Просьба уже показывалась работой: мелькать здесь нечему.
            age: Duration::MAX,
        });
        ranges.collect()
    }

    /// Stop в общей полосе.
    pub(super) fn stop_awaited(&mut self, number: AwaitedNumber) {
        match number {
            AwaitedNumber::Order(number) => self.stop_order(number),
            AwaitedNumber::Range(request) => {
                #[cfg(test)]
                super::reached::note(FORGET);
                // Чем кончилось, видно по самой полосе: просьба из неё уйдёт.
                let _ = self.controller.order(FORGET, &ForgetInput { request });
            }
        }
    }

    /// Говорит фону, что сейчас на экране: можно ли занимать видеокарту, решает он сам. `now` — время окна в секундах.
    pub(super) fn tell_attention(&self, now: f64) {
        self.engine_ports.attention().watch(Sight {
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
