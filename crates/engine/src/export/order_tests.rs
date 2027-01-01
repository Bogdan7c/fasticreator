//! Экспорт целиком, каким его ведёт помощник: кодер открыт раньше, чем физика откроет и закроет видео, а готовому падению верят, только прочитав его файл до конца.
use super::{
    super::queue::ExportQueue, super::request::tests::request, physics_tests::agreed_beforehand, *,
};
use crate::{
    export::fake,
    model::{
        mask::{MaskOwner, MaskShape, MaskTemplate},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Physics, PhysicsRole},
        project::{ClipSpec, LinkPolicy, MaskEdit, MediaPlace, NewTrackPlace, Speed},
    },
    solids::kept_tests::{Desk, Folder, spoil_piece},
    test_support::{DirectEdits as _, TempDir},
};
use media_engine::{
    films::FilmStyle,
    test_support::{gpu, has_opened_video, media, video_block_of},
};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// Сколько записывают: секунду, по ленте физики — один кусок из двух.
const WRITTEN: f64 = 1.0;
const FALLS_FOR: f64 = 2.0;
/// Столько ждут расчёта на программной карте.
const PATIENCE: Duration = Duration::from_secs(120);

fn seconds(at: f64) -> Time {
    Time::try_from_secs_f64(at).unwrap()
}

/// Составной клип с видео внутри вырезан маской и падает целиком. Форму такого предмета видно только на картинке, и ради неё физика открывает видео сама. Одному видео под маской хватило бы
/// самой маски, без файла.
fn falling_video(file: &Path) -> Project {
    let mut film = Project::new(Default::default());
    let length = seconds(FALLS_FOR);
    let spec = MediaSourceSpec::new("sprite", MediaStreams::only(MediaKind::Video), length);
    let source = film.add_source(spec.with_path(file.to_str().unwrap()));
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let clip = ClipSpec::media("sprite", source.unwrap(), range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let clip = film.insert_media(clip, place).unwrap().main.clip;
    let folded = film.fold_into_compound(&[clip], LinkPolicy::PreserveLinks);
    let whole = folded.unwrap().clips[0];
    let cut = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0)),
    };
    film.edit_clip_mask(whole, cut).unwrap();
    film.set_clip_physics(whole, Some(Physics::new(PhysicsRole::Solid)))
        .unwrap();
    film
}

fn sprite(folder: &TempDir) -> PathBuf {
    let made = media(
        "sprite.mov",
        "-f lavfi -i color=white:s=160x160:r=30:d=2,format=rgba,geq=r=200:g=40:b=40:a='if(lt(X+Y,160),255,0)' -c:v qtrle",
    );
    let file = folder.file("sprite.mov");
    std::fs::copy(made, &file).unwrap();
    file
}

fn task_of(project: &Project, output: &Path) -> ExportTask {
    let mut queue = ExportQueue::alone(Box::new(fake::FakeRunner::default()), 1);
    let order = request(project, output.to_str().unwrap());
    let shelves = Shelves::of_system(crate::shelves::FootageLooks::usual());
    queue
        .submit(order, project, FilmStyle::default(), &shelves)
        .unwrap();
    let mut task = ExportTask::new(queue.jobs()[0].snapshot(), Duration::MAX).unwrap();
    task.end_ticks = MediaTime::from_secs_f64(WRITTEN).ticks();
    (task.width, task.height) = (320, 180);
    (task.frame_rate_numerator, task.frame_rate_denominator) = (30, 1);
    task
}

/// Сняв силуэт, физика закрывает видео сама, и запись для этого не нужна: кодер, который открыли бы после монтажа с ней, получил бы отказ.
#[test]
fn physics_closes_a_video_by_itself() {
    let folder = TempDir::new("export-closing");
    let project = falling_video(&sprite(&folder));
    let task = task_of(&project, &folder.file("film.mp4"));
    let block = video_block_of(folder.path());
    let (gpu, offline) = (gpu(), HashSet::new());
    let (knowledge, automation) = (Knowledge::default(), SoundAutomation::default());
    let backstage = Backstage::new(
        &gpu,
        &task,
        (&project, &knowledge),
        ReadyPaths::default(),
        &offline,
        &automation,
        &AtomicBool::new(false),
    );
    let coder = ExportCoder::ready_picture();
    let falling = backstage.with_falls(&backstage.shelves, &coder).unwrap();
    let started = Instant::now();
    while block.admits_encoder().is_ok() {
        assert!(started.elapsed() < PATIENCE, "видео так и не закрыли");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(falling);
}

#[test]
fn the_coder_opens_before_physics_opens_a_video() {
    let folder = TempDir::new("export-order");
    let project = falling_video(&sprite(&folder));
    let output = folder.file("film.mp4");
    let task = task_of(&project, &output);
    let block = video_block_of(folder.path());
    let has_opened = Cell::new(false);
    let open = |_: &ExportErrand, _: &ExportSettings| {
        assert!(!has_opened_video(folder.path()), "физика уже снимает");
        block.admits_encoder()?;
        has_opened.set(true);
        Ok(ExportCoder::ready_picture())
    };
    let heard = (&Control::default(), agreed_beforehand().heard);
    perform(&task, heard, &open).unwrap();
    assert!(has_opened.get() && output.is_file());
    assert!(has_opened_video(folder.path()), "видео никто не читал");
}

/// Монтаж этого проекта, рядом с которым лежит готовая физика, и всё, из чего его собирают.
struct Hall {
    folder: Folder,
    output: TempDir,
    project: Project,
    kept: PathBuf,
}

impl Hall {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let mut project = Project::new(Default::default());
        let track = project.add_track(crate::model::project::TrackKind::Text, "T");
        let range = TimeRange::new(Time::ZERO, seconds(FALLS_FOR)).unwrap();
        let letter = ClipSpec::text("Буква", "o", range);
        let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
        project.add_clip(track, letter).unwrap();
        let kept = Desk::open(&project, &folder).keep();
        Self {
            output: TempDir::new(name),
            folder,
            project,
            kept,
        }
    }

    /// Собирает монтаж для записи, зовёт `act` и пишет. Ответ — взята ли физика из файла и чем кончилась запись.
    fn writes(&self, act: impl FnOnce()) -> (bool, Result<(), Stop>) {
        let mut task = task_of(&self.project, &self.output.file("film.mp4"));
        task.kept_physics = self.folder.shelf().beside_project;
        let (gpu, offline) = (gpu(), HashSet::new());
        let (knowledge, automation) = (Knowledge::default(), SoundAutomation::default());
        let cancel = AtomicBool::new(false);
        let backstage = Backstage::new(
            &gpu,
            &task,
            (&self.project, &knowledge),
            ReadyPaths::default(),
            &offline,
            &automation,
            &cancel,
        );
        let settings = settings(&task);
        let coder = ExportCoder::ready_picture();
        let trusted = backstage.trusted(&coder, &settings, &|| true);
        let (timeline, physics) = trusted.unwrap();
        assert!(!physics.is_recounted(), "монтаж собран по прежнему расчёту");
        let is_kept = !backstage.shelves.physics.is_taken_by_spoiled(&self.kept);
        act();
        let heard = (&cancel, &agreed_beforehand());
        let outcome = write_down(&self.project, &physics, heard, &mut |_| {}, |watch| {
            let errand = ExportErrand::default();
            export_for(errand, coder, &gpu, &timeline, &settings, &cancel, watch)
        });
        (is_kept, outcome)
    }
}

/// В отрезок попадает только первый кусок ленты, а испорчен второй. Удары и звон всё равно взяты из описания этого файла, и верить ему нельзя: видно это раньше первого кадра.
#[test]
fn a_spoiled_fall_is_found_before_the_first_frame() {
    let hall = Hall::new("export-spoiled");
    let (is_kept, outcome) = hall.writes(|| ());
    assert!(is_kept && outcome.is_ok(), "{outcome:?}");
    spoil_piece(&hall.kept, 1);
    let (is_kept, outcome) = hall.writes(|| ());
    assert!(!is_kept && outcome.is_ok(), "{outcome:?}");
}

/// Файл сверили, а посреди записи он испортился. Начало уже нарисовано по нему, и досчитанное здесь к нему не приставляют: видео нет, а причина названа.
#[test]
fn a_fall_lost_while_writing_ends_the_film() {
    let hall = Hall::new("export-lost");
    let (_, outcome) = hall.writes(|| spoil_piece(&hall.kept, 0));
    let Err(Stop::Failed(HelperFailure::Engine(EngineRefusal::PhysicsLost))) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(!hall.output.file("film.mp4").exists());
}
