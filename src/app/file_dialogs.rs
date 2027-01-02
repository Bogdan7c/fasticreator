//! Системные диалоги выбора файла, которые не останавливают окно.
//!
//! Диалог рисует рабочий стол, и отвечает он тогда, когда выберет человек. Поэтому его ждёт
//! отдельный поток, а окно под ним спит, и будит его ответ. Одновременно открыт один
//! диалог: второй вопрос, заданный поверх первого, не задаётся.

use crate::model::ids::ClipId;
use protocol::ConnectorId;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use super::caption_actions::chosen_for_subtitles;
use super::creative_actions::EffectDestination;
use super::picker::{DrawingChoice, FilePicker};
use crate::model::ids::{CompoundId, MediaId, TableId};
use crate::ui::inspector::FontTarget;
use crate::workspace::storage::make_corner_in;
use crate::{
    engine::{answering::Answering, ports::exports::FileView},
    session::{project::ChosenFile, works::FileSeen},
};
use effect_catalog::EffectFiles;
use media_engine::playback::Wake;
use property::Id;

/// Для чего спрашивают файл. Возвращается вместе с ответом: к этому времени
/// выделение и открытые окна могли измениться.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePurpose {
    OpenProject,
    /// Куда записать проект: предложенное имя, вместе с папкой, если она известна.
    SaveProject {
        suggested: PathBuf,
    },
    ImportMedia,
    /// Новый файл для источника, который потерялся.
    RelinkMedia(MediaId),
    /// Рисунки SVG.
    ImportDrawing,
    /// Другой файл для графики.
    RelinkDrawing(CompoundId),
    /// Другой файл для таблицы.
    RelinkTable(TableId),
    /// Таблица цвета для этих клипов.
    Lut(EffectDestination),
    /// Шрифт для этих титров.
    Font(FontTarget),
    /// Где держать кеш.
    CacheFolder,
    /// Куда записать готовое видео.
    ExportVideo {
        suggested: PathBuf,
    },
    /// Папка для набора видео.
    ExportFolder,
    /// Картинка вместо той, которой не нашлось: в ячейке написано `cell`.
    RowPicture {
        cell: String,
    },
    /// Картинка для частиц этого клипа.
    ParticlePicture(ClipId),
    /// Папка, в которую выгрузить эффект.
    ExportEffect {
        id: Id,
        files: EffectFiles,
    },
    /// Куда записать субтитры.
    ExportSubtitles {
        suggested: PathBuf,
    },
    /// Где держать журнал того, что помнит редактор.
    DiagnosticsFolder,
    /// Папка, где чужой программе можно читать и писать.
    DoorFolder(ConnectorId),
    /// Куда записать отчёт о происшествии.
    SaveReport {
        suggested: PathBuf,
    },
}

/// Ответ человека. Пустой список — диалог закрыт без выбора.
#[derive(Debug)]
pub struct FileAnswer {
    pub purpose: FilePurpose,
    pub files: Vec<PathBuf>,
    /// Место для проекта, каким оно было в миг ответа. Есть только у ответа на [`FilePurpose::SaveProject`].
    pub place: Option<ChosenFile>,
    /// Файл, который лежал под выбранным именем в миг ответа: заменить согласились его. Есть только у ответа на [`FilePurpose::ExportSubtitles`].
    pub lies: Option<FileSeen>,
    /// То же о видео. Есть только у ответа на [`FilePurpose::ExportVideo`].
    pub video_lies: Option<FileView>,
    /// Место кеша в выбранной папке: заведено сразу, чтобы негодную папку не запомнили. Есть только у ответа на [`FilePurpose::CacheFolder`].
    pub cache_corner: Option<io::Result<PathBuf>>,
}

struct OpenDialog {
    purpose: FilePurpose,
    answer: Receiver<Picked>,
}

/// Что выбрали в диалоге.
#[derive(Default)]
struct Picked {
    files: Vec<PathBuf>,
    place: Option<ChosenFile>,
    lies: Option<FileSeen>,
    video_lies: Option<FileView>,
    cache_corner: Option<io::Result<PathBuf>>,
}

impl Picked {
    /// Зовут в потоке диалога сразу после ответа: до следующего кадра окна под тем же именем успело бы появиться чужое.
    fn at_once(picker: &dyn FilePicker, purpose: &FilePurpose) -> Self {
        let mut files = show_dialog(picker, purpose);
        let is_place = matches!(purpose, FilePurpose::SaveProject { .. });
        let place = files.first().filter(|_| is_place);
        let place = place.cloned().map(ChosenFile::of);
        let mut lies = None;
        if let (FilePurpose::ExportSubtitles { .. }, Some(file)) = (purpose, files.first_mut()) {
            (*file, lies) = chosen_for_subtitles(file);
        }
        let is_video = matches!(purpose, FilePurpose::ExportVideo { .. });
        let video = files.first().filter(|_| is_video);
        let video_lies = video.and_then(|file| FileView::agreed_by_person(file));
        let is_cache = matches!(purpose, FilePurpose::CacheFolder);
        let folder = files.first().filter(|_| is_cache);
        let cache_corner = folder.map(|folder| make_corner_in(folder));
        Self {
            files,
            place,
            lies,
            video_lies,
            cache_corner,
        }
    }
}

pub struct FileDialogs {
    picker: Arc<dyn FilePicker>,
    open: Option<OpenDialog>,
    wake: Wake,
}

impl FileDialogs {
    /// `wake` зовут, когда диалог кончился: пока человек в нём, окно под ним спит.
    pub fn new(picker: Box<dyn FilePicker>, wake: Wake) -> Self {
        Self {
            picker: Arc::from(picker),
            open: None,
            wake,
        }
    }

    /// Дальше диалоги показывает он. Открытый прежним уже не нужен.
    pub fn use_picker(&mut self, picker: Box<dyn FilePicker>) {
        self.picker = Arc::from(picker);
        self.open = None;
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Открывает диалог. Пока открыт другой, просьба ничего не делает.
    pub fn ask(&mut self, purpose: FilePurpose) {
        if self.is_open() {
            return;
        }
        let (reply, answer) = channel();
        let picker = Arc::clone(&self.picker);
        let question = purpose.clone();
        let answering = Answering::new(reply, self.wake.clone());
        // Получателя уже нет, если от диалога отказались в самом редакторе.
        let show = move || answering.answer(Picked::at_once(picker.as_ref(), &question));
        if self.picker.waits_for_human() {
            let started = std::thread::Builder::new()
                .name("file-dialog".to_owned())
                .spawn(show);
            if let Err(error) = started {
                // Отправитель пропал вместе с потоком: вопрос закончится пустым ответом.
                eprintln!("Не удалось открыть диалог выбора файла: {error}");
            }
        } else {
            show();
        }
        self.open = Some(OpenDialog { purpose, answer });
    }

    /// Забирает ответ, когда он готов. Сорвавшийся диалог равен закрытому.
    pub fn take_answer(&mut self) -> Option<FileAnswer> {
        let picked = match self.open.as_ref()?.answer.try_recv() {
            Ok(picked) => picked,
            Err(TryRecvError::Disconnected) => Picked::default(),
            Err(TryRecvError::Empty) => return None,
        };
        let purpose = self.open.take()?.purpose;
        let Picked {
            files,
            place,
            lies,
            video_lies,
            cache_corner,
        } = picked;
        Some(FileAnswer {
            purpose,
            files,
            place,
            lies,
            video_lies,
            cache_corner,
        })
    }

    /// Проекта, которому выбирали место, больше нет: ответ был бы о другом.
    pub fn forget_the_place(&mut self) {
        let asked = self.open.as_ref().map(|dialog| &dialog.purpose);
        if matches!(asked, Some(FilePurpose::SaveProject { .. })) {
            self.give_up();
        }
    }

    /// Перестаёт ждать диалог, который завис или потерялся за другими окнами.
    /// Дальше это обычный отказ от выбора.
    pub fn give_up(&mut self) {
        if let Some(dialog) = &mut self.open {
            // Новый канал без отправителя: `take_answer` увидит закрытый диалог.
            dialog.answer = channel().1;
            // Отказ разбирают там же, где ответ, а на этом кадре там уже были.
            (self.wake)();
        }
    }
}

fn show_dialog(picker: &dyn FilePicker, purpose: &FilePurpose) -> Vec<PathBuf> {
    match purpose {
        FilePurpose::OpenProject => picker.pick_project_to_open().into_iter().collect(),
        FilePurpose::SaveProject { suggested } => {
            picker.pick_project_to_save(suggested).into_iter().collect()
        }
        FilePurpose::ImportMedia | FilePurpose::RelinkMedia(_) => picker.pick_media_files(),
        FilePurpose::ImportDrawing => picker.pick_drawings(DrawingChoice::Many),
        FilePurpose::RelinkDrawing(_) => picker.pick_drawings(DrawingChoice::One),
        FilePurpose::RelinkTable(_) => picker.pick_table_file().into_iter().collect(),
        FilePurpose::Lut(_) => picker.pick_lut_file().into_iter().collect(),
        FilePurpose::Font(_) => picker.pick_font_file().into_iter().collect(),
        FilePurpose::ExportVideo { suggested } => {
            picker.pick_video_to_save(suggested).into_iter().collect()
        }
        FilePurpose::RowPicture { .. } | FilePurpose::ParticlePicture(_) => {
            picker.pick_media_files()
        }
        FilePurpose::CacheFolder
        | FilePurpose::DiagnosticsFolder
        | FilePurpose::DoorFolder(_)
        | FilePurpose::ExportFolder
        | FilePurpose::ExportEffect { .. } => picker.pick_folder().into_iter().collect(),
        FilePurpose::SaveReport { suggested } => {
            picker.pick_report_to_save(suggested).into_iter().collect()
        }
        FilePurpose::ExportSubtitles { suggested } => picker
            .pick_subtitles_to_save(suggested)
            .into_iter()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// Диалог, который отвечает, только когда тест пришлёт файлы, и помнит, в каком потоке его показали.
    struct SlowPicker(
        Mutex<Receiver<Vec<PathBuf>>>,
        Arc<Mutex<Option<std::thread::ThreadId>>>,
    );

    impl FilePicker for SlowPicker {
        fn waits_for_human(&self) -> bool {
            true
        }
        fn pick_project_to_open(&self) -> Option<PathBuf> {
            self.pick_media_files().pop()
        }
        fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
            None
        }
        fn pick_media_files(&self) -> Vec<PathBuf> {
            *self.1.lock().unwrap() = Some(std::thread::current().id());
            self.0.lock().unwrap().recv().unwrap_or_default()
        }
        fn pick_lut_file(&self) -> Option<PathBuf> {
            None
        }
        fn pick_font_file(&self) -> Option<PathBuf> {
            None
        }
        fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
            None
        }
        fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    fn slow_dialogs() -> (std::sync::mpsc::Sender<Vec<PathBuf>>, FileDialogs) {
        let (human, answers) = channel();
        let picker = SlowPicker(Mutex::new(answers), Arc::default());
        (human, FileDialogs::new(Box::new(picker), Arc::new(|| {})))
    }

    fn wait_answer(dialogs: &mut FileDialogs) -> FileAnswer {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(answer) = dialogs.take_answer() {
                return answer;
            }
            assert!(Instant::now() < deadline, "диалог не ответил");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Системный диалог ждёт человека, поэтому всё, что делает `SystemFilePicker` (и проверка папки перед диалогом записи), идёт не в том потоке, что рисует окно.
    #[test]
    fn the_system_dialog_runs_off_the_drawing_thread() {
        assert!(crate::app::picker::SystemFilePicker::default().waits_for_human());
        let asked_on = Arc::new(Mutex::new(None));
        let (human, answers) = channel();
        let picker = SlowPicker(Mutex::new(answers), Arc::clone(&asked_on));
        let mut dialogs = FileDialogs::new(Box::new(picker), Arc::new(|| {}));
        // Ответ лежит заранее: диалог в этом же потоке не завис бы, а выдал себя.
        human.send(vec![PathBuf::from("film.mp4")]).unwrap();
        dialogs.ask(FilePurpose::ImportMedia);
        wait_answer(&mut dialogs);
        let dialog = asked_on.lock().unwrap().expect("диалог показан");
        assert_ne!(dialog, std::thread::current().id());
    }

    #[test]
    fn window_keeps_running_while_the_dialog_waits_for_a_human() {
        let (human, mut dialogs) = slow_dialogs();
        dialogs.ask(FilePurpose::ImportMedia);
        assert!(dialogs.take_answer().is_none());
        assert!(dialogs.is_open());

        // Второй вопрос поверх открытого диалога не подменяет первый.
        dialogs.ask(FilePurpose::OpenProject);
        human.send(vec!["/clip.mp4".into()]).unwrap();
        let answer = wait_answer(&mut dialogs);
        assert_eq!(answer.purpose, FilePurpose::ImportMedia);
        assert_eq!(answer.files, [PathBuf::from("/clip.mp4")]);
        assert!(!dialogs.is_open());
    }

    #[test]
    fn abandoned_and_crashed_dialogs_count_as_closed() {
        let (human, mut dialogs) = slow_dialogs();
        dialogs.ask(FilePurpose::ImportMedia);
        dialogs.give_up();
        assert!(dialogs.take_answer().unwrap().files.is_empty());
        assert!(!dialogs.is_open());
        drop(human);

        let (human, mut dialogs) = slow_dialogs();
        dialogs.ask(FilePurpose::OpenProject);
        drop(human);
        assert!(wait_answer(&mut dialogs).files.is_empty());
    }
}
