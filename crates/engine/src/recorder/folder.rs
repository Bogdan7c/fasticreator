//! Где лежат записи голоса.
//!
//! У сохранённого проекта папка стоит рядом с ним: её переносят и копируют вместе. Пока проект
//! не сохранён, записи лежат в данных программы. Там же и папка спасённого: до неё доходит, когда в обычную не выходит.
use media_engine::recording::TakeFolders;
use std::path::Path;

const FOLDER: &str = "Voice recordings";
/// Не «рядом с проектом»: диск, который отказал или который отключили, второй раз не спрашивают.
const RESCUED: &str = "Rescued voice recordings";

/// Папки записей проекта из файла `project`, а без него — внутри `program`. `None` — хранить
/// негде.
pub fn folders_for(project: Option<&Path>, program: Option<&Path>) -> Option<TakeFolders> {
    let beside = project.and_then(Path::parent);
    Some(TakeFolders {
        usual: beside.or(program)?.join(FOLDER),
        rescued: program.map(|own| own.join(RESCUED)),
        project: project.map(Path::to_owned),
    })
}

/// Записан ли этот файл здесь, а не принесён со стороны.
pub fn is_take(path: &str) -> bool {
    let folder = Path::new(path).parent().and_then(Path::file_name);
    folder.is_some_and(|name| name == FOLDER || name == RESCUED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_lie_beside_the_project_and_are_recognised_later() {
        let program = Path::new("/home/me/data");
        let project = Path::new("/home/me/Trip/Trip.fcreator");
        let beside = folders_for(Some(project), Some(program)).unwrap();
        assert_eq!(beside.usual, Path::new("/home/me/Trip").join(FOLDER));
        assert_eq!(beside.rescued, Some(program.join(RESCUED)));
        let unsaved = folders_for(None, Some(program)).unwrap();
        assert_eq!(unsaved.usual, program.join(FOLDER));
        assert_eq!(beside.project.as_deref(), Some(project));
        assert_eq!(unsaved.project, None);
        assert_eq!(folders_for(None, None), None);
        assert_eq!(folders_for(Some(project), None).unwrap().rescued, None);
        for folder in [beside.usual, beside.rescued.unwrap()] {
            assert!(is_take(folder.join("Voice 8.wav").to_str().unwrap()));
        }
        assert!(!is_take("/home/me/Voice 8.wav"));
    }
}
