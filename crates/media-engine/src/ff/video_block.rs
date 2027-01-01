//! Сторож видеоблока.
//!
//! Правило выстрадано на картах AMD: если в процессе закрыли декодер, который работал на видеоблоке, открытый после этого кодер подвешивает видеоблок, и сбрасывать его приходится всей
//! системе. Открыть кодер рядом с работающими декодерами можно, закрыть его раньше них — тоже. Поэтому процесс помнит, закрывался ли в нём декодер, а кодер открывают через одну дверь: опоздавший
//! получает отказ с именем, а не зависшую видеокарту.
//!
//! Второй декодер вместо первого — это тоже закрытый декодер: так бывает, когда следующий кадр лежит уже в другом файле. Поэтому кодер открывают сразу, как узнали размер кадра.
use crate::error::{EngineError, Result};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct VideoBlock {
    has_closed_decoder: AtomicBool,
}

static OF_PROCESS: VideoBlock = VideoBlock {
    has_closed_decoder: AtomicBool::new(false),
};

impl VideoBlock {
    /// Видеоблок глазами этого процесса.
    pub(crate) fn of_process() -> &'static Self {
        &OF_PROCESS
    }

    /// Закрывается декодер, который на нём работал. Говорят об этом раньше, чем он закроется.
    pub(crate) fn decoder_closes(&self) {
        self.has_closed_decoder.store(true, Ordering::SeqCst);
    }

    /// Можно ли ещё открыть здесь кодер.
    pub fn admits_encoder(&self) -> Result<()> {
        if self.has_closed_decoder.load(Ordering::SeqCst) {
            Err(EngineError::VideoBlockSpent)
        } else {
            Ok(())
        }
    }
}

/// Подставной видеоблок: настоящего на программной карте нет, а порядок, в котором открывают и закрывают, там такой же. Файлы своей папки проверка читает процессором, но в счёт они идут, как
/// если бы их читала видеокарта. Папка у каждой проверки своя, поэтому соседним она не мешает.
#[cfg(any(test, feature = "test-support"))]
pub mod stand {
    use super::VideoBlock;
    use std::{
        path::{Path, PathBuf},
        sync::{Mutex, PoisonError},
    };

    struct Stand {
        folder: PathBuf,
        block: &'static VideoBlock,
        has_opened: bool,
    }

    static STANDS: Mutex<Vec<Stand>> = Mutex::new(Vec::new());

    /// Видеоблок, на котором читают всё, что лежит в этой папке. Живёт до конца процесса: проверок немного, и места он не занимает.
    pub fn of_folder(folder: &Path) -> &'static VideoBlock {
        let block: &'static VideoBlock = Box::leak(Box::default());
        let mut all = STANDS.lock().unwrap_or_else(PoisonError::into_inner);
        all.push(Stand {
            folder: folder.to_owned(),
            block,
            has_opened: false,
        });
        block
    }

    /// Открывали ли хоть одно видео из этой папки с тех пор, как у неё появился свой видеоблок.
    pub fn has_opened(folder: &Path) -> bool {
        let all = STANDS.lock().unwrap_or_else(PoisonError::into_inner);
        let own = all.iter().rfind(|stand| stand.folder == folder);
        own.is_some_and(|stand| stand.has_opened)
    }

    /// Открывают этот файл.
    pub(crate) fn of_file(file: &Path) -> Option<&'static VideoBlock> {
        let mut all = STANDS.lock().unwrap_or_else(PoisonError::into_inner);
        let own = all
            .iter_mut()
            .rfind(|stand| file.starts_with(&stand.folder))?;
        own.has_opened = true;
        Some(own.block)
    }
}
