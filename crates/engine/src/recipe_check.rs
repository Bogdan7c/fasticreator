//! Итог пробы записи, которую владелец описал сам. Пробу делает помощник, поэтому ответ он
//! оставляет на диске.
use super::{cache_folder::cache_folder, helper_channel::HelperFailure};
use media_engine::films::{FilmRecipe, FilmTrial};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

const FOLDER: &str = "recipe-check";
const FILE: &str = "last.json";

/// Чем кончилась проба, которая состоялась.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Works(FilmTrial),
    /// Отказал кодер: такую запись он не делает.
    Unfit(HelperFailure),
}

/// Нужна только последняя проба: её и показывает окно.
#[derive(Serialize, Deserialize)]
struct Record {
    recipe: FilmRecipe,
    answer: Answer,
}

/// Оставляет ответ там, где его ждёт окно.
pub fn keep(recipe: &FilmRecipe, answer: Answer) -> io::Result<()> {
    remember(&cache_folder(FOLDER), recipe, answer)
}

fn remember(folder: &Path, recipe: &FilmRecipe, answer: Answer) -> io::Result<()> {
    let record = Record {
        recipe: recipe.clone(),
        answer,
    };
    fs::create_dir_all(folder)?;
    let unfinished = folder.join(format!("{}.part", std::process::id()));
    fs::write(&unfinished, serde_json::to_vec(&record)?)?;
    fs::rename(unfinished, folder.join(FILE))
}

/// Убирает прежний ответ. Зовут это перед пробой: помощник, который кончил и ничего не написал, иначе ответил бы чужими словами.
pub fn forget() -> io::Result<()> {
    forget_in(&cache_folder(FOLDER))
}

fn forget_in(folder: &Path) -> io::Result<()> {
    match fs::remove_file(folder.join(FILE)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// `None` — пробовали что-то другое или ответ не читается.
fn recall(folder: &Path, recipe: &FilmRecipe) -> Option<Answer> {
    let record: Record = serde_json::from_slice(&fs::read(folder.join(FILE)).ok()?).ok()?;
    (record.recipe == *recipe).then_some(record.answer)
}

pub fn last(recipe: &FilmRecipe) -> Option<Answer> {
    recall(&cache_folder(FOLDER), recipe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{refusal::EngineRefusal, test_support::TempDir};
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
        for answer in [
            Answer::Works(trial),
            Answer::Unfit("libx264: unknown preset".to_owned().into()),
            Answer::Unfit(EngineRefusal::GraphicsCard.into()),
        ] {
            remember(home.path(), &recipe, answer.clone()).unwrap();
            assert_eq!(recall(home.path(), &recipe), Some(answer));
        }
        let other = FilmRecipe {
            key_every: 9,
            ..recipe.clone()
        };
        assert_eq!(recall(home.path(), &other), None);
        for _ in 0..2 {
            forget_in(home.path()).unwrap();
            assert_eq!(recall(home.path(), &recipe), None);
        }
    }
}
