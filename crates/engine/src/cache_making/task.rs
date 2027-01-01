//! Задание помощнику.
use crate::{
    ahead::frames::FramesShelf,
    cutouts::CutoutRecipe,
    mask_making::FilmPart,
    shelves::{FootageLooks, Shelves},
    smooth_frames::SmoothRecipe,
    sound_graphs::{SoundChoices, SoundGraphs},
};
use crate::{
    model::{
        ids::CompoundId,
        project::{Project, SequenceId},
    },
    project_file::{self, ProjectRecord},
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
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CacheTask {
    /// Края кадров одного куска файла.
    Edges(EdgesTask),
    /// Кусок файла без шума.
    Clean { part: CleanPart, style: FilmStyle },
    /// Кусок файла с прибавленными деталями.
    Detail { part: DetailPart, style: FilmStyle },
    /// Плавные кадры одного файла.
    Smooth { part: SmoothPart, style: FilmStyle },
    /// Замеры, накидки и вырезанные предметы для файла. `project` — монтаж в формате файла проекта.
    Montage {
        project: String,
        part: FilmPart,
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
pub struct EdgesTask {
    source: PathBuf,
    profile: Option<String>,
    number: u32,
    style: FilmStyle,
}

/// Монтаж, который сейчас открыт в окне.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenMontage {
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
    /// Как считать графы звука. В кадрах их не слышно, но монтаж у помощника тот же, что в окне.
    sound: SoundChoices,
    /// Папка с физикой, закреплённой за проектом.
    kept_physics: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FramesTask {
    pub(crate) montage: OpenMontage,
    pub shelf: FramesShelf,
    pub part: i64,
    /// Что должно получиться. `None` — что получится: просили номер куска, а каким он выйдет, знает только помощник.
    print: Option<u64>,
    width: u32,
    height: u32,
    pub style: FilmStyle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeighTask {
    pub montage: OpenMontage,
    pub parts: Vec<i64>,
    pub width: u32,
    pub height: u32,
    /// Копии, по которым монтаж сейчас показывают. `None` — по оригиналам.
    pub proxies: Option<ProxiesInUse>,
}

/// Копии, по которым идёт показ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxiesInUse {
    pub scale: ProxyScale,
    /// Файлы, которые и с копией показывают по оригиналу.
    pub without: Vec<PathBuf>,
}

impl OpenMontage {
    /// Снимок открытого проекта.
    pub fn of(project: &Project, shelves: &Shelves) -> Result<Self, String> {
        let text = project_file::encode(ProjectRecord::excerpt(project))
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
            sound: *shelves.sounds.choices(),
        })
    }

    /// Те же полки, что у окна.
    pub(super) fn shelves(&self) -> Shelves {
        let looks = FootageLooks {
            noise: self.noise,
            detail: self.detail,
            smooth: self.smooth,
        };
        Shelves {
            sounds: SoundGraphs::on_processor(self.sound),
            ..Shelves::of_task(looks, self.recipe.clone(), self.kept_physics.clone())
        }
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
    /// Склейка, отпечаток которой известен: выйдет другой — монтаж уже не тот, и работа не начнётся.
    pub fn new(montage: OpenMontage, shelf: FramesShelf, order: &StackOrder) -> Self {
        Self {
            print: Some(order.print.number()),
            ..Self::of_part(montage, shelf, order.part, (order.size, order.style))
        }
    }

    /// Весь кусок с этим номером, каким бы он ни вышел.
    pub const fn of_part(
        montage: OpenMontage,
        shelf: FramesShelf,
        part: i64,
        (size, style): (PixelSize, FilmStyle),
    ) -> Self {
        Self {
            montage,
            shelf,
            part,
            print: None,
            width: size.width,
            height: size.height,
            style,
        }
    }

    pub(super) const fn size(&self) -> PixelSize {
        PixelSize {
            width: self.width,
            height: self.height,
        }
    }

    /// Пишет ли их один и тот же кодер: монтаж, размер и запись у них общие.
    pub(super) fn shares_a_coder_with(&self, other: &Self) -> bool {
        (self.size(), self.style) == (other.size(), other.style) && self.montage == other.montage
    }

    /// Что должно получиться. `None` — что получится.
    pub fn print(&self) -> Option<StackPrint> {
        self.print.map(StackPrint::from_number)
    }

    pub const fn order(&self, print: StackPrint) -> StackOrder {
        StackOrder {
            part: self.part,
            print,
            size: self.size(),
            style: self.style,
        }
    }
}

impl CacheTask {
    /// Кадры, которые рисуют. `None` — дело не о них.
    pub(super) const fn frames(&self) -> Option<&FramesTask> {
        match self {
            Self::Frames(task) => Some(task),
            _ => None,
        }
    }

    pub fn edges(part: &EdgePart, style: FilmStyle) -> Self {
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
}
