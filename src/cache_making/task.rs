//! Задание помощнику.
use crate::engine::{
    cutouts::CutoutRecipe,
    shelves::{FootageLooks, Shelves},
    smooth_frames::SmoothRecipe,
    solids::KeptShelf,
};
use crate::{
    model::{
        ids::CompoundId,
        project::{Project, SequenceId},
    },
    project_file,
};
use color::Profile;
use media_engine::{
    denoise::{CleanPart, NoiseLook},
    detail::{DetailLook, DetailPart},
    films::{FilmFormat, FilmRecipe, FilmStyle},
    proxies::{ProxyPart, ProxyScale},
    smooth::SmoothPart,
    stacks::{StackOrder, StackPrint},
    steady::EdgePart,
    timeline::PixelSize,
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum CacheTask {
    /// Края кадров одного куска файла.
    Edges(EdgesTask),
    /// Кусок файла без шума.
    Clean { part: CleanPart, style: FilmStyle },
    /// Кусок файла с прибавленными деталями.
    Detail { part: DetailPart, style: FilmStyle },
    /// Плавные кадры одного файла.
    Smooth { part: SmoothPart, style: FilmStyle },
    /// Замеры и накидки для всего монтажа. `project` — он сам в формате файла проекта.
    Montage {
        project: String,
        /// Чем вырезать предметы.
        recipe: CutoutRecipe,
    },
    /// Готовые кадры одного куска монтажа.
    Frames(FramesTask),
    /// Сколько стоят кадры этих кусков, если рисовать их вживую.
    Weigh(WeighTask),
    /// Проба формата: справится ли с ним эта видеокарта и как быстро.
    Trial { format: FilmFormat },
    /// Проба записи, которую владелец описал сам.
    Check { recipe: FilmRecipe },
    /// С каким трудом разбирается файл, если читать его с этого момента, в тиках.
    WeighFile { source: PathBuf, from: i64 },
    /// Лёгкая копия одного куска файла.
    Proxy { part: ProxyPart, recipe: FilmRecipe },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct EdgesTask {
    source: PathBuf,
    profile: Option<String>,
    number: u32,
    style: FilmStyle,
}

/// Монтаж, который сейчас открыт в окне.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OpenMontage {
    /// Проект в формате своего файла.
    project: String,
    /// Составной клип, внутри которого стоит окно. `None` — главный монтаж.
    inside: Option<u64>,
    /// Чем вырезать предметы: с другим рецептом нашлись бы не те маски.
    recipe: CutoutRecipe,
    /// Как рисовать плавные кадры.
    smooth: SmoothRecipe,
    /// Как чистить шум.
    noise: NoiseLook,
    /// Как прибавлять детали.
    detail: DetailLook,
    /// Папка с физикой, закреплённой за проектом.
    kept_physics: Option<PathBuf>,
}

/// На какую полку класть кадры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FramesShelf {
    /// Для обычного показа.
    Playback,
    /// Для проверки по исходникам.
    Originals,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct FramesTask {
    pub(crate) montage: OpenMontage,
    pub(crate) shelf: FramesShelf,
    pub(crate) part: i64,
    print: u64,
    width: u32,
    height: u32,
    pub(crate) style: FilmStyle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct WeighTask {
    pub(crate) montage: OpenMontage,
    pub(crate) parts: Vec<i64>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Копии, по которым монтаж сейчас показывают. `None` — по оригиналам.
    pub(crate) proxies: Option<ProxiesInUse>,
}

/// Копии, по которым идёт показ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProxiesInUse {
    pub(crate) scale: ProxyScale,
    /// Файлы, которые и с копией показывают по оригиналу.
    pub(crate) without: Vec<PathBuf>,
}

impl OpenMontage {
    /// Снимок открытого проекта.
    pub(crate) fn of(project: &Project, shelves: &Shelves) -> Result<Self, String> {
        let text = project_file::encode(project)
            .map_err(|error| format!("The project cannot be handed over: {error:?}"))?;
        Ok(Self {
            project: String::from_utf8(text).map_err(|error| error.to_string())?,
            inside: match project.open_sequence() {
                SequenceId::Root => None,
                SequenceId::Compound(compound) => Some(compound.value()),
            },
            recipe: shelves.recipe.as_ref().clone(),
            kept_physics: shelves.physics.beside_project.clone(),
            smooth: SmoothRecipe::of(&shelves.smooth),
            noise: shelves.clean.look(),
            detail: shelves.detail.look(),
        })
    }

    /// Как улучшать кадры, чтобы подошли те же готовые копии, что и у окна.
    pub(super) const fn looks(&self) -> FootageLooks {
        FootageLooks {
            noise: self.noise,
            detail: self.detail,
            smooth: self.smooth,
        }
    }

    pub(super) fn physics(&self) -> KeptShelf {
        KeptShelf {
            beside_project: self.kept_physics.clone(),
            ..KeptShelf::of_system()
        }
    }

    pub(super) fn recipe(&self) -> Arc<CutoutRecipe> {
        Arc::new(self.recipe.clone())
    }

    pub(super) fn project(&self) -> Result<Project, String> {
        let project = project_file::decode(self.project.as_bytes())
            .map_err(|error| format!("The project cannot be read: {error:?}"))?;
        let sequence = self.inside.map_or(SequenceId::Root, |compound| {
            SequenceId::Compound(CompoundId::from_value(compound))
        });
        project
            .opened_at(sequence)
            .map_err(|error| format!("The compound clip cannot be opened: {error:?}"))
    }
}

impl FramesTask {
    pub(crate) fn new(montage: OpenMontage, shelf: FramesShelf, order: &StackOrder) -> Self {
        Self {
            montage,
            shelf,
            part: order.part,
            print: order.print.number(),
            width: order.size.width,
            height: order.size.height,
            style: order.style,
        }
    }

    pub(crate) const fn order(&self) -> StackOrder {
        StackOrder {
            part: self.part,
            print: StackPrint::from_number(self.print),
            size: PixelSize {
                width: self.width,
                height: self.height,
            },
            style: self.style,
        }
    }
}

impl CacheTask {
    pub(crate) fn edges(part: &EdgePart, style: FilmStyle) -> Self {
        Self::Edges(EdgesTask {
            source: part.source.clone(),
            profile: part.profile.map(|profile| profile.key().to_owned()),
            number: part.number,
            style,
        })
    }
}

impl EdgesTask {
    pub(super) fn part(&self) -> Result<EdgePart, String> {
        let profile = self.profile.as_deref().map(|key| {
            Profile::from_key(key).ok_or_else(|| format!("Unknown color profile {key}"))
        });
        Ok(EdgePart {
            source: self.source.clone(),
            profile: profile.transpose()?,
            number: self.number,
        })
    }

    pub(super) const fn style(&self) -> FilmStyle {
        self.style
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::films::FilmQuality;

    #[test]
    fn a_part_comes_back_from_the_task_as_it_was() {
        let part = EdgePart {
            source: "/clips/a b.mov".into(),
            profile: Some(Profile::SLog3),
            number: 7,
        };
        let style = FilmStyle {
            format: FilmFormat::Av1,
            quality: FilmQuality::High,
        };
        let text = serde_json::to_string(&CacheTask::edges(&part, style)).unwrap();
        let CacheTask::Edges(task) = serde_json::from_str(&text).unwrap() else {
            panic!("{text}");
        };
        assert_eq!(task.part(), Ok(part));
        assert_eq!(task.style(), style);
    }

    /// С другими числами помощник искал бы и клал не те готовые копии, что ждёт окно.
    #[test]
    fn the_helper_improves_footage_the_way_the_window_does() {
        let project = Project::new(crate::model::settings::ProjectSettings::default());
        let usual = FootageLooks::usual();
        let mut chosen = usual;
        chosen.noise.neighbours += 1;
        chosen.detail.calm += 1;
        chosen.smooth.look.samples += 1;
        chosen.smooth.shutter = 0.75;
        for looks in [usual, chosen] {
            let window = Shelves::of_system(looks);
            let handed = OpenMontage::of(&project, &window).unwrap();
            let text = serde_json::to_string(&handed).unwrap();
            let heard: OpenMontage = serde_json::from_str(&text).unwrap();
            assert_eq!(heard.looks(), looks);
        }
    }
}
