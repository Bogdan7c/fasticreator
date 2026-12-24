//! Итог пробы записи, которую владелец описал сам. Пробу делает помощник, поэтому числа он
//! оставляет на диске.
use super::cache_folder::cache_folder;
use media_engine::films::{FilmRecipe, FilmTrial};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

pub(crate) const FOLDER: &str = "recipe-check";
const FILE: &str = "last.json";

/// Нужна только последняя проба: её и показывает окно.
#[derive(Serialize, Deserialize)]
struct Record {
    recipe: FilmRecipe,
    trial: FilmTrial,
}

pub(crate) fn remember(folder: &Path, recipe: &FilmRecipe, trial: FilmTrial) -> io::Result<()> {
    let record = Record {
        recipe: recipe.clone(),
        trial,
    };
    fs::create_dir_all(folder)?;
    let unfinished = folder.join(format!("{}.part", std::process::id()));
    fs::write(&unfinished, serde_json::to_vec(&record)?)?;
    fs::rename(unfinished, folder.join(FILE))
}

/// `None` — пробовали что-то другое или ответ не читается.
pub(crate) fn recall(folder: &Path, recipe: &FilmRecipe) -> Option<FilmTrial> {
    let record: Record = serde_json::from_slice(&fs::read(folder.join(FILE)).ok()?).ok()?;
    (record.recipe == *recipe).then_some(record.trial)
}

pub(crate) fn last(recipe: &FilmRecipe) -> Option<FilmTrial> {
    recall(&cache_folder(FOLDER), recipe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::time::Duration;

    #[test]
    fn the_answer_belongs_to_the_recipe_that_was_tried() {
        let home = TempDir::new("recipe-check");
        let trial = FilmTrial {
            frame_bytes: 9_000,
            write: Duration::from_millis(7),
            read: Duration::from_millis(3),
        };
        let recipe = FilmRecipe::default();
        assert_eq!(recall(home.path(), &recipe), None);
        remember(home.path(), &recipe, trial).unwrap();
        assert_eq!(recall(home.path(), &recipe), Some(trial));
        let other = FilmRecipe {
            key_every: 9,
            ..recipe
        };
        assert_eq!(recall(home.path(), &other), None);
    }
}
