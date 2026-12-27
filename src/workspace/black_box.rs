//! Что редактор помнит о себе: раздел `[black_box]` файла настроек.
//!
//! Значения по умолчанию берутся из [`recorder::Settings::default`], второй копии здесь нет. Свой ключ один —
//! [`keep_last_seconds`](BlackBoxSettings::keep_last_seconds). В окне настроек есть память, подробность, диск,
//! его место, срок и папка; остальное правят в файле: пороги признаков (`[black_box.triggers]`), сколько
//! держать фрагментов и что делать, когда места нет (`most_fragments`, `when_full`), глубокий захват
//! (`[black_box.captures]`), состав отчёта (`[black_box.package]`), редкие сроки (`[black_box.pace]`).
//! Таблицу одного порога пишут целиком: `enabled` и само число.
//! Нелепое число прижимает к пределу сам рекордер, и страница об этом говорит.

use recorder::{Captures, Disk, Levels, Memory, Pace, PackageSettings, Settings, Triggers};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, path::PathBuf, time::Duration};
use trace::Level;

/// Байт в мегабайте этой ручки. Двоичный, как у умолчаний рекордера: иначе 512 МиБ читались бы как «536».
const MEGABYTE: u64 = 1 << 20;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BlackBoxSettings {
    /// Сколько прошлого берёт кнопка «Keep the last minute», в секундах.
    pub keep_last_seconds: u32,
    pub memory: Memory,
    pub disk: Disk,
    pub triggers: Triggers,
    pub captures: Captures,
    pub package: PackageSettings,
    pub pace: Pace,
}

/// Насколько подробно помнить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// По записи на событие жизни.
    Events,
    /// Ещё и длительности: по ним называется причина.
    Timings,
}

impl Default for BlackBoxSettings {
    fn default() -> Self {
        let Settings {
            memory,
            disk,
            triggers,
            captures,
            package,
            pace,
        } = Settings::default();
        Self {
            keep_last_seconds: 60,
            memory,
            disk,
            triggers,
            captures,
            package,
            pace,
        }
    }
}

impl BlackBoxSettings {
    pub const KEEP_LAST_LIMITS: RangeInclusive<u32> = 5..=3600;
    /// Что предлагает окно. Из файла можно задать любое число мегабайт в пределах рекордера.
    pub const DISK_LIMITS_MB: RangeInclusive<u32> = 1..=1_000_000;

    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Настройки для рекордера. `usual_folder` — куда писать на диск, если человек папку не называл.
    pub fn recorder(&self, usual_folder: Option<PathBuf>) -> Settings {
        let mut disk = self.disk.clone();
        disk.folder = disk.folder.or(usual_folder);
        Settings {
            memory: self.memory.clone(),
            disk,
            triggers: self.triggers.clone(),
            captures: self.captures.clone(),
            package: self.package.clone(),
            pace: self.pace.clone(),
        }
    }

    pub fn keep_last(&self) -> Duration {
        let limits = Self::KEEP_LAST_LIMITS;
        let seconds = self.keep_last_seconds.clamp(*limits.start(), *limits.end());
        Duration::from_secs(seconds.into())
    }

    /// «С длительностями», если хоть одна подсистема пишет их в память.
    pub fn detail(&self) -> Detail {
        if self.memory.levels.deepest() >= Level::Telemetry {
            Detail::Timings
        } else {
            Detail::Events
        }
    }

    /// Выбор в окне ставит один уровень всем подсистемам обоих приёмников.
    pub fn set_detail(&mut self, detail: Detail) {
        let level = match detail {
            Detail::Events => Level::Events,
            Detail::Timings => Level::Telemetry,
        };
        self.memory.levels = Levels::everywhere(level);
        self.disk.levels = Levels::everywhere(level);
    }

    pub fn disk_quota_mb(&self) -> u32 {
        u32::try_from(self.disk.quota_bytes / MEGABYTE).unwrap_or(u32::MAX)
    }

    /// То же число не переписывается: в файле могло стоять не кратное мегабайту.
    pub fn set_disk_quota_mb(&mut self, megabytes: u32) {
        if megabytes != self.disk_quota_mb() {
            self.disk.quota_bytes = u64::from(megabytes) * MEGABYTE;
        }
    }

    /// Сколько дней держать файлы. `None` — пока есть место.
    pub fn keep_days(&self) -> Option<u64> {
        let kept = self.disk.keep_for?;
        Some(kept.as_secs() / DAY.as_secs())
    }

    pub fn set_keep_days(&mut self, days: Option<u64>) {
        if days != self.keep_days() {
            self.disk.keep_for = days.map(|days| DAY * u32::try_from(days).unwrap_or(u32::MAX));
        }
    }
}
