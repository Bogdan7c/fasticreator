//! Одно дело работы впрок: что делает помощник и под каким именем это помнят.
use crate::{
    cache_making::CacheTask,
    engine::{
        ahead::{
            footage::{FootageJob, FootageKind},
            proxies::ProxyJob,
        },
        cache_kind::CacheKind,
    },
};
use media_engine::{detail::DetailLook, films::FilmStyle};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// Кадры файла: без шума, с деталями или плавные.
    Footage(FootageJob, FilmStyle),
    /// Лёгкая копия файла или замер ради неё.
    Proxy(ProxyJob),
}

impl Piece {
    /// Одно и то же дело узнают по этому имени: что, из чего и как. Место в монтаже в него не входит — правка дела не меняет.
    pub fn key(&self) -> String {
        match self {
            Self::Footage(job, style) => format!("{job:?}:{style:?}"),
            Self::Proxy(ProxyJob::Weigh { source, .. }) => format!("weigh:{}", source.display()),
            Self::Proxy(job @ ProxyJob::Make { .. }) => format!("{job:?}"),
        }
    }

    pub fn task(&self) -> CacheTask {
        match self {
            Self::Footage(job, style) => {
                let style = *style;
                match job.clone() {
                    FootageJob::Clean(part) => CacheTask::Clean { part, style },
                    FootageJob::Detail(part) => CacheTask::Detail { part, style },
                    FootageJob::Smooth(part) => CacheTask::Smooth { part, style },
                }
            }
            Self::Proxy(ProxyJob::Weigh { source, from }) => CacheTask::WeighFile {
                source: source.clone(),
                from: from.ticks(),
            },
            Self::Proxy(ProxyJob::Make { part, recipe }) => CacheTask::Proxy {
                part: part.clone(),
                recipe: recipe.clone(),
            },
        }
    }

    /// На какую полку это ляжет. `None` — дело ничего не пишет.
    pub const fn shelf(&self) -> Option<CacheKind> {
        match self {
            Self::Footage(job, _) => Some(shelf_of(job.kind())),
            Self::Proxy(ProxyJob::Make { .. }) => Some(CacheKind::Proxies),
            Self::Proxy(ProxyJob::Weigh { .. }) => None,
        }
    }

    /// Готовое с каких полок дело читает.
    pub const fn made_from(&self) -> &'static [CacheKind] {
        match self {
            Self::Footage(FootageJob::Detail(_), _) => &[CacheKind::CleanFootage],
            Self::Footage(FootageJob::Smooth(_), _) => {
                &[CacheKind::CleanFootage, CacheKind::DetailedFootage]
            }
            Self::Footage(FootageJob::Clean(_), _) | Self::Proxy(_) => &[],
        }
    }

    /// Скольким кускам или кадрам этого файла оно прибавит готового. `None` — дело не о нём.
    pub fn improves(&self, kind: FootageKind, source: &Path) -> Option<usize> {
        match self {
            Self::Footage(job, _) if job.kind() == kind && job.source() == source => {
                Some(job.size())
            }
            Self::Footage(..) | Self::Proxy(_) => None,
        }
    }

    /// Какие детали прибавляют. `None` — дело не о них.
    pub const fn detail_look(&self) -> Option<DetailLook> {
        match self {
            Self::Footage(FootageJob::Detail(part), _) => Some(part.look),
            Self::Footage(..) | Self::Proxy(_) => None,
        }
    }

    /// Уступает ли начатое руке на ползунке и просьбам, которых ждут. Улучшенный файл дорог и нужен самому экспорту: его доделывают.
    pub const fn is_light(&self) -> bool {
        matches!(self, Self::Proxy(_))
    }
}

pub const fn shelf_of(kind: FootageKind) -> CacheKind {
    match kind {
        FootageKind::Clean => CacheKind::CleanFootage,
        FootageKind::Detail => CacheKind::DetailedFootage,
        FootageKind::Smooth => CacheKind::SmoothFrames,
    }
}
