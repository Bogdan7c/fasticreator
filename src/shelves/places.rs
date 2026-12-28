//! Где лежат полки. Списки — рядом с настройками, папки — в личной папке программы, а шаблоны ещё и там, где велели настройки.
use super::records::ListsPlace;
use crate::{
    font_shelf::{FontShelf, data_folder},
    template_shelf,
    workspace::{SettingsHome, WorkspaceSettings},
};
use std::path::PathBuf;

const EFFECTS_FOLDER: &str = "effects";
const TEMPLATES_FOLDER: &str = "templates";
/// Распакованные картинки шаблонов. Чистка кэша сюда не заходит: на них ссылаются проекты.
const TEMPLATE_FILES_FOLDER: &str = "template-files";

#[derive(Debug, Clone, Default)]
pub struct ShelfPlaces {
    /// Файлы JSON.
    pub(super) lists: ListsPlace,
    /// Папка своих эффектов и таблиц цвета. `None` — держать их негде.
    pub(super) effects: Option<PathBuf>,
    pub(super) templates: Option<template_shelf::ShelfPlaces>,
    pub(super) fonts: FontShelf,
}

impl ShelfPlaces {
    /// Обычные места этого человека.
    pub fn of(settings: &SettingsHome) -> Self {
        let fonts = FontShelf::system();
        Self::within(settings.folder(), data_folder(), fonts, &settings.now())
    }

    /// Полки в названных папках: `lists` — файлы JSON, `own` — всё остальное.
    pub fn within(
        lists: Option<PathBuf>,
        own: Option<PathBuf>,
        fonts: FontShelf,
        settings: &WorkspaceSettings,
    ) -> Self {
        let templates = own.as_ref().map(|own| template_shelf::ShelfPlaces {
            templates: settings
                .templates
                .folder
                .clone()
                .unwrap_or_else(|| own.join(TEMPLATES_FOLDER)),
            files: own.join(TEMPLATE_FILES_FOLDER),
            fonts: fonts.folder().map(PathBuf::from),
            most_bytes: settings.templates.most_bytes(),
        });
        Self {
            lists: lists.map_or(ListsPlace::Nowhere, ListsPlace::Folder),
            effects: own.map(|own| own.join(EFFECTS_FOLDER)),
            templates,
            fonts,
        }
    }

    /// Списки в памяти, а папок нет вовсе: проверке диск не нужен.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        let lists = ListsPlace::InMemory;
        Self {
            lists,
            ..Self::default()
        }
    }

    /// Все полки внутри одной папки проверки.
    #[cfg(test)]
    pub fn inside(folder: &std::path::Path) -> Self {
        let own = Some(folder.join("data"));
        let fonts = FontShelf::at(folder.join("data/fonts"));
        let settings = WorkspaceSettings::default();
        Self::within(Some(folder.join("config")), own, fonts, &settings)
    }
}
