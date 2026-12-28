//! Настройки графа звука. Их хранит и отдаёт приложение, здесь только хорошие умолчания и разумные пределы.
use serde::{Deserialize, Serialize};
use sound::Passes;
use std::time::Duration;

/// Как граф считается, пока человек слушает.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LivePace {
    /// Отсчётов в одном блоке. Меньше — быстрее отзывается ручка, больше — меньше отправок видеокарте.
    pub block_frames: u32,
    /// Сколько блоков отправлено вперёд. Это запас на случай, когда видеокарта занята.
    pub blocks_ahead: u32,
    /// Сколько ждать блок с его отправки. Дольше — он опоздал, и вместо него звучит запасной путь. Столько же
    /// опоздания подряд не могут отнять у запаса проигрывателя все вместе, сколько бы графов ни звучало.
    pub patience: Duration,
    /// Сколько поток звука может сразу отдать эталонам, которые догоняют опоздавшую видеокарту. Не хватило — догоняют
    /// по мере игры, а до тех пор звучит `late`. Вместе с `patience` это меньше запаса проигрывателя.
    pub catch_up_patience: Duration,
    /// Какую долю сыгранного звука можно потом потратить на ожидание и на эталоны. Остальное время — сведению.
    pub waiting_share: f32,
    /// Сколько всего тратить на графы, пока проигрыватель только запускается: звука ещё нет, и ждать можно дольше.
    pub start_patience: Duration,
    /// Через сколько после сбоя звать видеокарту снова.
    pub return_after: Duration,
    /// Сколько видеокарта вправе подряд заниматься прогревом. Столько самое большее подождёт из-за него кадр или соседний
    /// звук; прогрев подлиннее едет кусками. Больше — граф с долгим хвостом скорее звучит точно.
    pub warm_up_slice: Duration,
    /// Как часто снимать состояние графа с долгим хвостом. По снимку прыжок назад и повторный пуск сразу звучат точно.
    pub snapshot_every: Duration,
    /// Сколько видеопамяти отдать снимкам одного графа, в мебибайтах. Ноль — не снимать.
    pub snapshot_mebibytes: u32,
}

/// Как граф считается для файла: крупными блоками и без часов.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilePace {
    pub block_frames: u32,
    pub blocks_ahead: u32,
    /// Дольше этого видеокарта не считает ничего: она зависла, и файл останавливается с ошибкой.
    pub patience: Duration,
}

/// Чем заменить блок, который не посчитал никто: видеокарта опоздала или отказала, а процессорного эталона у графа нет
/// или он ещё не догнал.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LatePolicy {
    /// Звук плавно стихает и так же плавно возвращается.
    #[default]
    Silence,
    /// Звучит то, что пришло на вход графа: эффект на миг пропадает, а клип слышен.
    Unprocessed,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphSettings {
    pub live: LivePace,
    pub file: FilePace,
    /// Сливать ли соседние узлы в один шейдер. На звук не влияет, только на скорость.
    pub passes: Passes,
    /// Ниже этого уровня звука уже не слышно: по нему считаются хвост и прогрев.
    pub quiet_db: f32,
    /// Выше этого уровня звук графа не выпускают: громче бывает только у сломанного узла.
    pub loudest_db: f32,
    /// За сколько ручка доходит до нового значения, если её повернули посреди звучания.
    pub glide: Duration,
    /// За сколько сглаживается стык, когда звук переходит от видеокарты к запасному пути и обратно.
    pub seam: Duration,
    /// За сколько точный ход сменяет короткий: хвосты того, что звучало до пуска, проступают плавно.
    pub handover: Duration,
    /// Самый долгий прогрев вживую. Столько звука перед местом пуска читают и столько недавнего помнят. Графу с хвостом
    /// длиннее пропущенное начало хвоста вернёт только время.
    pub longest_catch_up: Duration,
    pub late: LatePolicy,
}

impl Default for GraphSettings {
    fn default() -> Self {
        Self {
            live: LivePace {
                block_frames: 256,
                blocks_ahead: 3,
                patience: Duration::from_millis(40),
                catch_up_patience: Duration::from_millis(100),
                waiting_share: 0.75,
                start_patience: Duration::from_millis(500),
                return_after: Duration::from_secs(1),
                warm_up_slice: Duration::from_millis(4),
                snapshot_every: Duration::from_secs(2),
                snapshot_mebibytes: 32,
            },
            file: FilePace {
                block_frames: 4096,
                blocks_ahead: 2,
                patience: Duration::from_secs(20),
            },
            passes: Passes::Fused,
            quiet_db: -80.0,
            loudest_db: 24.0,
            glide: Duration::from_millis(5),
            seam: Duration::from_millis(5),
            handover: Duration::from_millis(100),
            longest_catch_up: Duration::from_secs(20),
            late: LatePolicy::Silence,
        }
    }
}

/// Короче этого блока отправка дороже самого счёта. От этого же числа считается самая короткая обратная связь.
pub(super) const SHORTEST_BLOCK: u32 = 64;
const LONGEST_BLOCK: u32 = 16_384;
const MOST_AHEAD: u32 = 16;

impl GraphSettings {
    /// Те же настройки в разумных пределах: число из испорченного файла не вешает звук и не съедает память.
    #[must_use]
    pub fn within_reason(mut self) -> Self {
        let usual = Self::default();
        let sane = |value: f32, usual: f32, least: f32, most: f32| {
            if value.is_finite() {
                value.clamp(least, most)
            } else {
                usual
            }
        };
        let live = &mut self.live;
        live.block_frames = live.block_frames.clamp(SHORTEST_BLOCK, LONGEST_BLOCK);
        live.blocks_ahead = live.blocks_ahead.clamp(1, MOST_AHEAD);
        live.patience = live.patience.min(Duration::from_secs(1));
        live.catch_up_patience = live.catch_up_patience.min(Duration::from_secs(1));
        // Ноль оставил бы граф без запаса до следующего пуска.
        live.waiting_share = sane(live.waiting_share, usual.live.waiting_share, 0.01, 0.95);
        live.start_patience = live.start_patience.min(Duration::from_secs(10));
        let shortest_slice = Duration::from_micros(100);
        live.warm_up_slice = live
            .warm_up_slice
            .clamp(shortest_slice, Duration::from_secs(10));
        live.snapshot_every = live
            .snapshot_every
            .clamp(Duration::from_millis(100), Duration::from_secs(60));
        live.snapshot_mebibytes = live.snapshot_mebibytes.min(4096);
        let file = &mut self.file;
        file.block_frames = file.block_frames.clamp(SHORTEST_BLOCK, LONGEST_BLOCK);
        file.blocks_ahead = file.blocks_ahead.clamp(1, MOST_AHEAD);
        file.patience = file.patience.max(Duration::from_millis(100));
        self.quiet_db = sane(self.quiet_db, usual.quiet_db, -140.0, -20.0);
        self.loudest_db = sane(self.loudest_db, usual.loudest_db, 0.0, 60.0);
        self.glide = self.glide.min(Duration::from_secs(1));
        self.seam = self.seam.min(Duration::from_millis(100));
        self.handover = self.handover.min(Duration::from_secs(5));
        self.longest_catch_up = self.longest_catch_up.min(Duration::from_secs(60));
        self
    }

    /// Доля громкости, ниже которой звука не слышно.
    pub(super) fn quiet(&self) -> f32 {
        ratio(self.quiet_db)
    }

    /// Самый большой отсчёт, который граф вправе отдать.
    pub(super) fn loudest(&self) -> f32 {
        ratio(self.loudest_db)
    }

    /// Самый длинный блок, под который занимается память.
    pub(super) fn longest_block(&self) -> u32 {
        self.live.block_frames.max(self.file.block_frames)
    }

    /// Мест в кольце: сколько блоков бывает в пути вместе с брошенными при прыжке.
    pub(super) fn slots(&self) -> usize {
        let ahead = self.live.blocks_ahead.max(self.file.blocks_ahead) as usize;
        2 * (ahead + 1)
    }
}

fn ratio(decibels: f32) -> f32 {
    10f32.powf(decibels / 20.0)
}

/// Сколько отсчётов длится этот срок.
pub(super) fn frames_of(length: Duration, sample_rate: u32) -> u32 {
    (length.as_secs_f64() * f64::from(sample_rate)).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_brought_back_to_reason() {
        let mut settings = GraphSettings::default();
        assert_eq!(settings.within_reason(), settings);
        settings.live.block_frames = 0;
        settings.file.block_frames = u32::MAX;
        settings.live.blocks_ahead = 0;
        settings.quiet_db = f32::NAN;
        settings.live.patience = Duration::from_secs(1000);
        settings.live.catch_up_patience = Duration::from_secs(1000);
        settings.live.waiting_share = 7.0;
        settings.live.warm_up_slice = Duration::ZERO;
        settings.live.snapshot_every = Duration::ZERO;
        settings.live.snapshot_mebibytes = u32::MAX;
        settings.handover = Duration::from_secs(1000);
        let sane = settings.within_reason();
        assert_eq!((sane.live.block_frames, sane.live.blocks_ahead), (64, 1));
        assert_eq!(sane.file.block_frames, LONGEST_BLOCK);
        assert_eq!(sane.quiet_db, -80.0);
        assert_eq!(sane.live.patience, Duration::from_secs(1));
        assert_eq!(sane.live.catch_up_patience, Duration::from_secs(1));
        assert_eq!(sane.live.waiting_share, 0.95);
        assert_eq!(sane.live.warm_up_slice, Duration::from_micros(100));
        assert_eq!(sane.live.snapshot_every, Duration::from_millis(100));
        assert_eq!(sane.live.snapshot_mebibytes, 4096);
        assert_eq!(sane.handover, Duration::from_secs(5));
    }
}
