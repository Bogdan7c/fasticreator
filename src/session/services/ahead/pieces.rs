//! Одно дело работы впрок: что делает помощник и под каким именем это помнят.
use crate::{
    cache_making::{CacheTask, FramesTask, OpenMontage, ProxiesInUse, WeighTask},
    engine::{
        ahead::{
            footage::{FootageJob, FootageKind},
            frames::{FrameJob, FramesShelf},
            proxies::{ProxyJob, ProxyRules},
        },
        cache_kind::CacheKind,
        frame_costs::Footage,
        shelves::Shelves,
    },
    model::project::Project,
};
use media_engine::{
    detail::DetailLook,
    films::{FilmCoder, FilmFormat, FilmStyle},
    stacks::StackOrder,
    steady::EdgePart,
    timeline::PixelSize,
};
use std::path::Path;

/// Плёнки, из которых рисуют готовые кадры.
const DRAWN_FROM: &[CacheKind] = &[
    CacheKind::Edges,
    CacheKind::CleanFootage,
    CacheKind::DetailedFootage,
    CacheKind::SmoothFrames,
];

/// Кадры куска с этим номером, каким бы он ни вышел: монтажа, о котором просили, на экране нет, и отпечатков его никто не знает.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnseenPart {
    pub shelf: FramesShelf,
    pub part: i64,
    pub size: PixelSize,
    pub style: FilmStyle,
}

/// Чем помощник соберёт тот же монтаж, что и мы.
pub struct Materials<'a> {
    pub document: &'a Project,
    pub shelves: &'a Shelves,
    /// По каким копиям монтаж показывают: цена кадра от них другая.
    pub proxies: &'a ProxyRules,
}

impl Materials<'_> {
    fn montage(&self) -> Result<OpenMontage, String> {
        OpenMontage::of(self.document, self.shelves)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// Края кадров, у которых убирают тряску.
    Edges(EdgePart, FilmStyle),
    /// Кадры файла: без шума, с деталями или плавные.
    Footage(FootageJob, FilmStyle),
    /// Лёгкая копия файла или замер ради неё.
    Proxy(ProxyJob),
    /// Готовые кадры монтажа или их замер.
    Frames(FrameJob),
    UnseenFrames(UnseenPart),
}

impl Piece {
    /// Одно и то же дело узнают по этому имени: что, из чего и как. Место в монтаже в него не входит — правка дела не меняет.
    pub fn key(&self) -> String {
        match self {
            Self::Edges(part, style) => format!("{part:?}:{style:?}"),
            Self::Footage(job, style) => format!("{job:?}:{style:?}"),
            Self::Proxy(ProxyJob::Weigh { source, .. }) => format!("weigh:{}", source.display()),
            Self::Proxy(job @ ProxyJob::Make { .. }) => format!("{job:?}"),
            Self::Frames(FrameJob::Render(shelf, order)) => {
                let (print, size, style) = (order.print, order.size, order.style);
                format!("{shelf:?}:{print:?}:{size:?}:{style:?}")
            }
            Self::Frames(job @ FrameJob::Weigh { .. }) => format!("{job:?}"),
            Self::UnseenFrames(part) => format!("{part:?}"),
        }
    }

    /// Из какого одного файла его делают. `None` — из монтажа: в имя такого дела приметы файлов входят сами.
    pub fn file(&self) -> Option<&Path> {
        match self {
            Self::Edges(part, _) => Some(&part.source),
            Self::Footage(job, _) => Some(job.source()),
            Self::Proxy(ProxyJob::Weigh { source, .. }) => Some(source),
            Self::Proxy(ProxyJob::Make { part, .. }) => Some(&part.source),
            Self::Frames(_) | Self::UnseenFrames(_) => None,
        }
    }

    /// Откладывают ли его, пока кеш полон. Края — нет: весят они мало, а без них крупнее и картинка в окне, и готовые кадры.
    pub const fn waits_for_room(&self) -> bool {
        !matches!(self, Self::Edges(..))
    }

    /// Задание помощнику. Кадрам нужен весь монтаж, и отказ — о нём: его не записать.
    pub fn task(&self, from: &Materials<'_>) -> Result<CacheTask, String> {
        Ok(match self {
            Self::Edges(part, style) => CacheTask::edges(part, *style),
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
            Self::Frames(FrameJob::Render(shelf, order)) => {
                CacheTask::Frames(FramesTask::new(from.montage()?, *shelf, order))
            }
            Self::Frames(FrameJob::Weigh { parts, shown }) => {
                let proxies = ProxiesInUse {
                    scale: from.proxies.scale,
                    without: from.proxies.never.clone(),
                };
                CacheTask::Weigh(WeighTask {
                    montage: from.montage()?,
                    parts: parts.iter().map(|(part, _)| *part).collect(),
                    width: shown.size.width,
                    height: shown.size.height,
                    proxies: (shown.footage == Footage::Proxies).then_some(proxies),
                })
            }
            Self::UnseenFrames(own) => {
                let look = (own.size, own.style);
                let task = FramesTask::of_part(from.montage()?, own.shelf, own.part, look);
                CacheTask::Frames(task)
            }
        })
    }

    /// Какой кусок каких кадров рисуют. `None` — дело не о них, или каким он выйдет, ещё неизвестно.
    pub const fn drawn(&self) -> Option<(FramesShelf, StackOrder)> {
        match self {
            Self::Frames(FrameJob::Render(shelf, order)) => Some((*shelf, *order)),
            _ => None,
        }
    }

    /// Каким форматом видеокарты это пишут. `None` — ничего не пишут или пишет процессор.
    pub const fn written_by(&self) -> Option<FilmFormat> {
        match self {
            Self::Edges(_, style) | Self::Footage(_, style) => Some(style.format),
            Self::Proxy(ProxyJob::Make { recipe, .. }) => match recipe.coder {
                FilmCoder::Card(format) => Some(format),
                FilmCoder::Processor(_) => None,
            },
            Self::Frames(FrameJob::Render(_, order)) => Some(order.style.format),
            Self::UnseenFrames(own) => Some(own.style.format),
            Self::Proxy(ProxyJob::Weigh { .. }) | Self::Frames(FrameJob::Weigh { .. }) => None,
        }
    }

    /// На какую полку это ляжет. `None` — дело ничего не пишет.
    pub const fn shelf(&self) -> Option<CacheKind> {
        match self {
            Self::Edges(..) => Some(CacheKind::Edges),
            Self::Footage(job, _) => Some(job.kind().shelf()),
            Self::Proxy(ProxyJob::Make { .. }) => Some(CacheKind::Proxies),
            Self::Frames(FrameJob::Render(shelf, _)) => Some(shelf.kind()),
            Self::UnseenFrames(own) => Some(own.shelf.kind()),
            Self::Proxy(ProxyJob::Weigh { .. }) | Self::Frames(FrameJob::Weigh { .. }) => None,
        }
    }

    /// Готовое с каких полок дело читает.
    pub const fn made_from(&self) -> &'static [CacheKind] {
        match self {
            Self::Footage(FootageJob::Detail(_), _) => &[CacheKind::CleanFootage],
            Self::Footage(FootageJob::Smooth(_), _) => {
                &[CacheKind::CleanFootage, CacheKind::DetailedFootage]
            }
            Self::Edges(..) | Self::Footage(FootageJob::Clean(_), _) | Self::Proxy(_) => &[],
            Self::Frames(_) | Self::UnseenFrames(_) => DRAWN_FROM,
        }
    }

    /// Какой кусок краёв достраивают. `None` — дело не о них.
    pub const fn edges(&self) -> Option<&EdgePart> {
        match self {
            Self::Edges(part, _) => Some(part),
            _ => None,
        }
    }

    /// Скольким кускам или кадрам этого файла оно прибавит готового. `None` — дело не о нём.
    pub fn improves(&self, kind: FootageKind, source: &Path) -> Option<usize> {
        match self {
            Self::Footage(job, _) if job.kind() == kind && job.source() == source => {
                Some(job.size())
            }
            _ => None,
        }
    }

    /// Какие детали прибавляют. `None` — дело не о них.
    pub const fn detail_look(&self) -> Option<DetailLook> {
        match self {
            Self::Footage(FootageJob::Detail(part), _) => Some(part.look),
            _ => None,
        }
    }

    /// Уступает ли начатое руке на ползунке и просьбам, которых ждут. Улучшенный файл и края дороги и нужны самому экспорту: их доделывают. А проверку по исходникам просили сами.
    pub const fn is_light(&self) -> bool {
        match self {
            Self::Edges(..)
            | Self::Footage(..)
            | Self::Frames(FrameJob::Render(FramesShelf::Originals, _)) => false,
            Self::UnseenFrames(own) => matches!(own.shelf, FramesShelf::Playback),
            Self::Proxy(_) | Self::Frames(_) => true,
        }
    }

    /// Мерят ли скорость кадра. Пока видеокарта занята другим, замер солжёт.
    pub const fn is_weighing_frames(&self) -> bool {
        matches!(self, Self::Frames(FrameJob::Weigh { .. }))
    }
}
