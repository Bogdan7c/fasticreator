//! Как считать инструменты и обработку звука: раздел `[sound_graphs]` файла настроек. Своей страницы в окне у него нет:
//! обычных чисел хватает всем, а трогают их, когда видеокарта занята чем-то ещё или хвост нужен длиннее. Читают его при
//! запуске.
//!
//! Умолчания берутся у движка через [`SoundChoices::default`], второй копии здесь нет. Нелепое число прижимает к пределу он
//! же. Не вынесено сюда одно: слияние соседних узлов в один шейдер — на звук оно не влияет, а нужно только при разборе ошибок.
use crate::engine::sound_graphs::SoundChoices;
use crate::preferences::described::described;
use media_engine::audio::{FilePace, GraphSettings, LatePolicy, LivePace};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct SoundGraphSettings {
        /// Отсчётов в одном блоке, пока слушают. Меньше — ручка отзывается быстрее, больше — меньше отправок видеокарте.
        #[setting(choice().after_restart().engineering())]
        pub live_block: u32,
        /// Сколько блоков посчитано вперёд: запас на случай, когда видеокарта занята.
        #[setting(choice().after_restart().engineering())]
        pub live_blocks_ahead: u32,
        /// Сколько ждать опоздавший блок. Дольше — вместо него звучит запасной путь.
        #[setting(choice().after_restart().engineering())]
        pub patience_ms: f32,
        /// Сколько поток звука может сразу отдать процессору, который догоняет опоздавшую видеокарту.
        #[setting(choice().after_restart().engineering())]
        pub catch_up_patience_ms: f32,
        /// Какую долю сыгранного звука можно потратить на ожидание, в процентах.
        #[setting(choice().after_restart().engineering())]
        pub waiting_share: f32,
        /// Сколько ждать первый звук после пуска.
        #[setting(choice().after_restart().engineering())]
        pub start_patience_ms: f32,
        /// Через сколько после сбоя звать видеокарту снова.
        #[setting(choice().after_restart().engineering())]
        pub return_after_ms: f32,
        /// Сколько видеокарта вправе подряд вспоминать прошлый звук: столько самое большее подождёт из-за этого кадр.
        #[setting(choice().after_restart().engineering())]
        pub warm_up_slice_ms: f32,
        /// Как часто запоминать состояние звука с долгим хвостом: по нему прыжок назад сразу звучит точно.
        #[setting(choice().after_restart().engineering())]
        pub snapshot_every_seconds: f32,
        /// Сколько видеопамяти отдать этой памяти у одного графа, в мегабайтах. Ноль — не запоминать.
        #[setting(choice().after_restart().engineering())]
        pub snapshot_megabytes: u32,
        /// Сколько прошлого звука вспоминать при пуске с середины.
        #[setting(choice().after_restart().engineering())]
        pub longest_catch_up_seconds: f32,
        /// Отсчётов в одном блоке, когда пишут файл.
        #[setting(choice().after_restart().engineering())]
        pub file_block: u32,
        /// Сколько блоков посчитано вперёд, когда пишут файл.
        #[setting(choice().after_restart().engineering())]
        pub file_blocks_ahead: u32,
        /// Дольше этого видеокарта, которая пишет файл, не молчит: она зависла.
        #[setting(choice().after_restart().engineering())]
        pub file_patience_seconds: f32,
        /// Тише этого звук считается неслышным, в децибелах: по нему отмеряют хвосты.
        #[setting(choice().after_restart())]
        pub quiet_db: f32,
        /// Громче этого звук графа не выпускают, в децибелах: так громко бывает только у сломанного узла.
        #[setting(choice().after_restart())]
        pub loudest_db: f32,
        /// За сколько ручка доходит до нового значения, если её повернули посреди звучания.
        #[setting(choice().after_restart())]
        pub glide_ms: f32,
        /// За сколько сглаживается переход от видеокарты к запасному пути и обратно.
        #[setting(choice().after_restart())]
        pub seam_ms: f32,
        /// За сколько проступают хвосты того, что звучало до пуска.
        #[setting(choice().after_restart())]
        pub handover_ms: f32,
        /// Что слышно, если звук не успел никто.
        #[setting(choice().after_restart())]
        pub when_late: WhenLate,
        /// Сколько самое большее звучит хвост за концом клипа.
        #[setting(choice().after_restart())]
        pub longest_tail_seconds: f32,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenLate {
    /// Звук плавно стихает и так же возвращается.
    Silence,
    /// Звук без обработки: эффект на миг пропадает, а клип слышен.
    Unprocessed,
}

impl From<LatePolicy> for WhenLate {
    fn from(policy: LatePolicy) -> Self {
        match policy {
            LatePolicy::Silence => Self::Silence,
            LatePolicy::Unprocessed => Self::Unprocessed,
        }
    }
}

impl From<WhenLate> for LatePolicy {
    fn from(choice: WhenLate) -> Self {
        match choice {
            WhenLate::Silence => Self::Silence,
            WhenLate::Unprocessed => Self::Unprocessed,
        }
    }
}

/// Длиннее часа здесь не бывает ничего: дальше пределы ставит движок.
const LONGEST: f32 = 3_600.0;

/// Секунды из файла; вместо не-числа — обычные.
fn seconds(typed: f32, usual: Duration) -> Duration {
    if typed.is_finite() {
        Duration::from_secs_f32(typed.clamp(0.0, LONGEST))
    } else {
        usual
    }
}

fn milliseconds(typed: f32, usual: Duration) -> Duration {
    seconds(typed / 1_000.0, usual)
}

fn in_milliseconds(length: Duration) -> f32 {
    length.as_secs_f32() * 1_000.0
}

impl SoundGraphSettings {
    /// Дольше пяти минут хвост держал бы видеокарту ради звука, которого никто не ждёт.
    pub const LONGEST_TAILS: RangeInclusive<f32> = 0.0..=300.0;

    /// Те же настройки, прижатые к пределам движка. По ним узнают и сами пределы: второй их копии здесь нет.
    pub(super) fn reined(self) -> Self {
        Self::from(self.choices())
    }

    /// Настройки в том виде, в каком их ждёт мост к движку.
    pub(crate) fn choices(&self) -> SoundChoices {
        let usual = SoundChoices::default();
        let (live, file) = (usual.graph.live, usual.graph.file);
        let graph = GraphSettings {
            live: LivePace {
                block_frames: self.live_block,
                blocks_ahead: self.live_blocks_ahead,
                patience: milliseconds(self.patience_ms, live.patience),
                catch_up_patience: milliseconds(self.catch_up_patience_ms, live.catch_up_patience),
                waiting_share: self.waiting_share / 100.0,
                start_patience: milliseconds(self.start_patience_ms, live.start_patience),
                return_after: milliseconds(self.return_after_ms, live.return_after),
                warm_up_slice: milliseconds(self.warm_up_slice_ms, live.warm_up_slice),
                snapshot_every: seconds(self.snapshot_every_seconds, live.snapshot_every),
                snapshot_mebibytes: self.snapshot_megabytes,
            },
            file: FilePace {
                block_frames: self.file_block,
                blocks_ahead: self.file_blocks_ahead,
                patience: seconds(self.file_patience_seconds, file.patience),
            },
            passes: usual.graph.passes,
            quiet_db: self.quiet_db,
            loudest_db: self.loudest_db,
            glide: milliseconds(self.glide_ms, usual.graph.glide),
            seam: milliseconds(self.seam_ms, usual.graph.seam),
            handover: milliseconds(self.handover_ms, usual.graph.handover),
            longest_catch_up: seconds(self.longest_catch_up_seconds, usual.graph.longest_catch_up),
            late: self.when_late.into(),
        };
        let tail = seconds(self.longest_tail_seconds, usual.longest_tail);
        SoundChoices {
            graph: graph.within_reason(),
            longest_tail: tail.min(Duration::from_secs_f32(*Self::LONGEST_TAILS.end())),
        }
    }
}

impl Default for SoundGraphSettings {
    fn default() -> Self {
        Self::from(SoundChoices::default())
    }
}

impl From<SoundChoices> for SoundGraphSettings {
    fn from(choices: SoundChoices) -> Self {
        let SoundChoices {
            graph,
            longest_tail,
        } = choices;
        let (live, file) = (graph.live, graph.file);
        Self {
            live_block: live.block_frames,
            live_blocks_ahead: live.blocks_ahead,
            patience_ms: in_milliseconds(live.patience),
            catch_up_patience_ms: in_milliseconds(live.catch_up_patience),
            waiting_share: live.waiting_share * 100.0,
            start_patience_ms: in_milliseconds(live.start_patience),
            return_after_ms: in_milliseconds(live.return_after),
            warm_up_slice_ms: in_milliseconds(live.warm_up_slice),
            snapshot_every_seconds: live.snapshot_every.as_secs_f32(),
            snapshot_megabytes: live.snapshot_mebibytes,
            longest_catch_up_seconds: graph.longest_catch_up.as_secs_f32(),
            file_block: file.block_frames,
            file_blocks_ahead: file.blocks_ahead,
            file_patience_seconds: file.patience.as_secs_f32(),
            quiet_db: graph.quiet_db,
            loudest_db: graph.loudest_db,
            glide_ms: in_milliseconds(graph.glide),
            seam_ms: in_milliseconds(graph.seam),
            handover_ms: in_milliseconds(graph.handover),
            when_late: graph.late.into(),
            longest_tail_seconds: longest_tail.as_secs_f32(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_engines_own() {
        let own = SoundGraphSettings::default().choices();
        let engine = SoundChoices::default();
        // Миллисекунды дробью теряют наносекунды, а услышать их нельзя.
        let close = |one: Duration, other: Duration| one.abs_diff(other) < Duration::from_micros(1);
        assert!(close(own.graph.live.patience, engine.graph.live.patience));
        assert!(close(
            own.graph.live.warm_up_slice,
            engine.graph.live.warm_up_slice
        ));
        assert!(close(own.graph.handover, engine.graph.handover));
        assert_eq!(own.longest_tail, engine.longest_tail);
        assert_eq!(own.graph.file, engine.graph.file);
        assert_eq!(
            (
                own.graph.live.block_frames,
                own.graph.live.waiting_share,
                own.graph.late
            ),
            (
                engine.graph.live.block_frames,
                engine.graph.live.waiting_share,
                engine.graph.late
            )
        );
        assert_eq!(own.graph.quiet_db, engine.graph.quiet_db);
    }

    #[test]
    fn every_choice_reaches_the_engine() {
        let text = "live_block = 128\nlive_blocks_ahead = 5\npatience_ms = 12.5\nsnapshot_megabytes = 0\n\
                    longest_catch_up_seconds = 3\nfile_block = 1024\nquiet_db = -60\nglide_ms = 20\n\
                    when_late = \"unprocessed\"\nlongest_tail_seconds = 4\n";
        let settings: SoundGraphSettings = toml::from_str(text).unwrap();
        let SoundChoices {
            graph,
            longest_tail,
        } = settings.choices();
        assert_eq!((graph.live.block_frames, graph.live.blocks_ahead), (128, 5));
        assert_eq!(graph.live.patience, Duration::from_micros(12_500));
        assert_eq!(graph.live.snapshot_mebibytes, 0);
        assert_eq!(graph.longest_catch_up, Duration::from_secs(3));
        assert_eq!((graph.file.block_frames, graph.quiet_db), (1024, -60.0));
        assert_eq!(graph.glide, Duration::from_millis(20));
        assert_eq!(graph.late, LatePolicy::Unprocessed);
        assert_eq!(longest_tail, Duration::from_secs(4));
    }

    #[test]
    fn silly_numbers_are_limited_and_typos_are_told() {
        let text = "live_block = 1\nquiet_db = 40\nlongest_tail_seconds = 1e9\npatience_ms = -5\n";
        let settings: SoundGraphSettings = toml::from_str(text).unwrap();
        let choices = settings.choices();
        assert_eq!(choices.graph.live.block_frames, 64);
        assert_eq!(choices.graph.live.patience, Duration::ZERO);
        assert_eq!(choices.graph.quiet_db, -20.0);
        assert_eq!(choices.longest_tail, Duration::from_secs(300));
        assert!(toml::from_str::<SoundGraphSettings>("live_blok = 3").is_err());
    }
}
