//! Маски и накидки, за которые службы берутся сами: чей черёд, кому уступают, что помнят и что слышит программа.
use super::*;
use crate::{
    engine::{
        cache_gate::CacheGates,
        cache_kind::CacheKind,
        mask_making::fake::{FakeMaskMaking, MakingProgress},
        shelves::Shelves,
    },
    export::{
        ExportAudio, ExportDesk, ExportFormat, ExportQuality, ExportRequest, RunEvent,
        fake::FakeRunner,
    },
    model::{
        ids::{ClipId, MaskId},
        mask::{MaskObject, MaskOwner, MaskTemplate, ObjectEdge},
        media::FileContent,
        project::{ClipSpec, LinkPolicy, MaskEdit, Speed},
        time::{TICKS_PER_SECOND, TimeRange},
    },
    session::services::objects::{
        ObjectMeans, Objects,
        masks::{
            FilmOf, FilmState, MaskTools,
            cover::COVER,
            cut_out::{CUT_OUT, CutOut},
        },
        trials::cut_film,
    },
    session::works::{craft::Craft as _, standing::Situation},
    test_support::TempDir,
};
use media_engine::{cutouts::Check, error::EngineError, timeline::CutoutNeed};

/// Стенд, где вырезан один предмет, а титр уходит за проходящих перед поверхностью. Делает всё подставной, ход задаёт проверка.
struct Studio {
    bench: Bench,
    making: FakeMaskMaking,
    runner: FakeRunner,
    desk: ExportDesk,
    clip: ClipId,
    title: ClipId,
    mask: MaskId,
}

impl Studio {
    fn new() -> Self {
        Self::choosing(|_| ())
    }

    /// `choose` меняет настройки человека раньше, чем откроется монтаж.
    fn choosing(choose: impl FnOnce(&mut Chosen)) -> Self {
        Self::beside(&CacheGates::default(), choose)
    }

    /// `gates` — полки, на которые ложится готовое: проверка их очищает.
    fn beside(gates: &CacheGates, choose: impl FnOnce(&mut Chosen)) -> Self {
        let table = Table::set(gates);
        choose(&mut table.bench.chosen.lock().unwrap());
        table.opens_the_film()
    }
}

/// Всё, что нужно до монтажа: службы, подставные сети и экспорт.
struct Table {
    bench: Bench,
    making: FakeMaskMaking,
    runner: FakeRunner,
    desk: ExportDesk,
}

impl Table {
    fn set(gates: &CacheGates) -> Self {
        let making = FakeMaskMaking::default();
        // Накидка здесь ни при чём, пока о ней не спросят.
        making.state().veil_progress = Some(MakingProgress::Ready);
        let runner = FakeRunner::default();
        let desk = ExportDesk::alone(Box::new(runner.clone()), 1);
        let bench = Bench::with(|tools| {
            tools.objects = Objects::new(
                ObjectMeans::default().masked_by(fake::masks(&making)),
                gates,
            );
            tools.models = fake::models_for_masks();
            // Проснуться по сроку здесь нельзя: словам окна верят дольше, чем длится проверка.
            tools.attention = attention::Attention::trusting(desk.clone(), PATIENCE * 10);
        });
        Self {
            bench,
            making,
            runner,
            desk,
        }
    }

    /// Открывает монтаж с маской, которую пора вырезать.
    fn opens_the_film(self) -> Studio {
        let (scene, film, mask) = cut_film();
        self.bench.host.open(Opened::new(film)).unwrap();
        Studio {
            bench: self.bench,
            making: self.making,
            runner: self.runner,
            desk: self.desk,
            clip: scene.clip,
            title: scene.title,
            mask,
        }
    }
}

impl Studio {
    fn until(&self, what: &str, is_so: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}; маски: {}",
                self.progress("masks.progress", self.clip)
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn begun(&self) -> usize {
        self.making.state().begun.len()
    }

    /// Просьба о маске: так просит и кнопка, и чужая программа.
    fn asks(&self) -> JobId {
        let mask = format!("mask:{}", self.mask.value());
        let input = json!({ "clip": named(self.clip), "mask": mask });
        self.bench.orders(self.bench.owner, CUT_OUT, input)
    }

    fn is_cutting(&self) -> bool {
        !self.making.state().cutting.is_empty()
    }

    fn makes(&self, progress: MakingProgress) {
        self.making.state().progress = Some(progress);
    }

    /// Что о ходе слышит программа.
    fn progress(&self, query: &str, clip: ClipId) -> Value {
        let input = json!({ "clip": named(clip) });
        self.bench.reads(self.bench.owner, query, input).unwrap()
    }

    fn state(&self) -> String {
        let told = self.progress("masks.progress", self.clip);
        told[0]["state"].as_str().unwrap_or("не названа").to_owned()
    }

    fn is(&self, state: &str) {
        self.until(state, || self.state() == state);
    }

    /// Служба узнала обо всём, что уже случилось: спрашивают её кругами, и второй круг начинается после того, как кончился первый.
    fn is_asked_again(&self) {
        let films = &self.bench.engine.objects().masks().cutouts;
        for _ in 0..2 {
            let before = films.rounds();
            self.edits_beside();
            self.until("вопроса", || films.rounds() > before);
        }
    }

    /// Служба узнала обо всём и взялась за то, за что берётся.
    fn is_heard(&self) {
        self.is_asked_again();
        let works = &self.bench.engine.works;
        self.until("дела", || {
            self.is_cutting() || !works.is_making(CUT_OUT)
        });
    }

    /// Правка, до которой маскам нет дела: метка на линейке.
    fn edits_beside(&self) {
        // На один кадр две метки не ставят.
        let known = self.bench.document().markers().len() as i64;
        let at = Time::from_ticks(TICKS_PER_SECOND * (known + 1) / 10);
        self.bench.person(EditorCommand::AddMarker { at });
    }

    /// Человек поправил маску: край ищут иначе, и плёнка нужна другая.
    fn changes_the_edge(&self, clip: ClipId, mask: MaskId) {
        let document = self.bench.document();
        let object = document.clip(clip).unwrap().mask(mask).unwrap().object();
        let mut object = object.unwrap().clone();
        object.edge = ObjectEdge::Hair;
        self.bench.person(EditorCommand::EditClipMask {
            clip,
            edit: MaskEdit::Object { mask, object },
        });
    }

    /// Рядом стоит ещё один клип того же файла, и на нём вырезан тот же предмет, но край у него — волосы: плёнка нужна другая.
    fn cuts_another(&self) -> (ClipId, MaskId) {
        let document = self.bench.document();
        let own = document.clip(self.clip).unwrap();
        let object = own.mask(self.mask).unwrap().object().unwrap();
        let object = MaskObject {
            edge: ObjectEdge::Hair,
            ..object.clone()
        };
        let before: Vec<ClipId> = self.clips();
        let media = own.media_source().unwrap();
        let range = TimeRange::new(Time::ZERO, own.duration()).unwrap();
        let spec = ClipSpec::media("again", media, range, Time::ZERO, Speed::NORMAL);
        self.bench.person(EditorCommand::ConnectClip { spec });
        let mut now = self.clips().into_iter();
        let clip = now.find(|clip| !before.contains(clip)).unwrap();
        self.bench.person(EditorCommand::EditClipMask {
            clip,
            edit: MaskEdit::Add {
                owner: MaskOwner::Clip,
                template: MaskTemplate::cut_out(object),
            },
        });
        (clip, self.mask_of(clip))
    }

    fn clips(&self) -> Vec<ClipId> {
        let document = self.bench.document();
        let clips = document.tracks().iter().flat_map(|track| track.clips());
        clips.map(|clip| clip.id()).collect()
    }

    fn mask_of(&self, clip: ClipId) -> MaskId {
        let document = self.bench.document();
        let clip = document.clip(clip).unwrap();
        let mut masks = clip.all_masks().map(|(_, mask)| mask);
        masks.find(|mask| mask.object().is_some()).unwrap().id()
    }

    fn plays(&self, is_playing: bool, mask: Option<MaskId>) {
        let attention = &self.bench.engine.works.tools().attention;
        attention.watch(attention::Sight {
            at: Duration::from_secs(1),
            version: 1,
            is_in_hand: false,
            is_playing,
            awaits_frame: false,
            looked_at: attention::LookedAt {
                mask,
                moment: Time::ZERO,
            },
        });
    }

    fn exports(&self, folder: &TempDir) {
        let document = self.bench.document();
        let settings = document.settings();
        let request = ExportRequest {
            output: folder.file("film.mp4"),
            publishing: Default::default(),
            range: TimeRange::new(Time::ZERO, document.content_duration()).unwrap(),
            frame_size: settings.frame_size(),
            frame_rate: settings.frame_rate(),
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            audio: ExportAudio::Muted,
            spare: Default::default(),
            row: None,
            frame: None,
        };
        let shelves = Shelves::within("/nonexistent");
        let mut queue = self.desk.queue();
        let submitted = queue.submit(request, &document, Default::default(), &shelves);
        submitted.unwrap();
        queue.advance();
    }
}

fn named(clip: ClipId) -> String {
    format!("clip:{}", clip.value())
}

fn reach(need: &CutoutNeed) -> f32 {
    need.cutout.edge.as_ref().unwrap().band.reach
}

/// Никто не просил, а маска вырезается, и программа видит, сколько готово. Документ от этого не меняется, а посчитанное второй раз не считают, сколько бы ни правили рядом.
#[test]
fn a_mask_is_cut_out_without_being_asked() {
    let studio = Studio::new();
    studio.is("working");
    studio.until("вырезания", || studio.is_cutting());
    studio.makes(MakingProgress::Working(0.5));
    let share = || studio.progress("masks.progress", studio.clip)[0]["progress"].clone();
    // У маски два показа: щелчок и правка, и первый готов наполовину.
    studio.until("четверти", || share() == json!(0.25));
    let revision = studio.bench.host.revision();
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
    assert_eq!(studio.bench.host.revision(), revision, "документ не тронут");
    assert_eq!(studio.begun(), 2);
    studio.is_heard();
    assert_eq!((studio.begun(), studio.state().as_str()), (2, "ready"));

    // Поправили маску — нужна другая плёнка.
    studio.changes_the_edge(studio.clip, studio.mask);
    studio.until("новой плёнки", || studio.begun() == 4);
    studio.is("ready");
    let begun = studio.making.state().begun.clone();
    assert!(reach(&begun[3]) > reach(&begun[0]));
}

/// Идёт показ — вырезание стоит и сети не трогает, а плёнки остаются у него. Остановили — продолжает с того же места.
#[test]
fn cutting_gives_way_to_a_show() {
    let studio = Studio::new();
    // О деле говорят «идёт» чуть раньше, чем берутся за первую плёнку, а показ застаёт его уже посреди неё.
    studio.until("вырезания", || studio.is_cutting());
    studio.makes(MakingProgress::Working(0.4));
    studio.plays(true, None);
    studio.is("paused");
    studio.until("паузы", || {
        let asked = studio.making.state().steps;
        std::thread::sleep(Duration::from_millis(30));
        studio.making.state().steps == asked
    });
    assert_eq!(studio.begun(), 1, "плёнки не закрывали");
    assert!(studio.is_cutting());
    studio.plays(false, None);
    studio.is("working");
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
    assert_eq!(studio.begun(), 2);
}

/// Писать в плёнку может кто-то один. Начался экспорт — вырезание её бросает, а кончился — берётся снова.
#[test]
fn an_export_has_the_films_for_itself() {
    let studio = Studio::new();
    studio.is("working");
    let folder = TempDir::new("masks-export");
    studio.exports(&folder);
    studio.until("плёнок", || !studio.is_cutting());
    studio.is("paused");
    let begun = studio.begun();
    studio.is_asked_again();
    assert_eq!(studio.begun(), begun, "экспорт досчитывает сам");
    studio.runner.send(RunEvent::Finished);
    studio.desk.queue().advance();
    studio.until("продолжения", || studio.is_cutting());
    let begun_at = |at: usize| studio.making.state().begun[at].clone();
    assert_eq!(begun_at(begun), begun_at(0), "продолжают с того же");
}

/// Маска под рукой обгоняет начатую, а брошенную потом досчитывают.
#[test]
fn the_mask_in_hand_overtakes_another() {
    let studio = Studio::new();
    studio.is("working");
    let (_, mask) = studio.cuts_another();
    let now = || {
        let state = studio.making.state();
        state.cutting.first().map(|(need, _)| reach(need))
    };
    studio.until("первой маски", || now().is_some());
    let first = now().unwrap();
    studio.plays(false, Some(mask));
    studio.until("второй маски", || {
        now().is_some_and(|own| own > first)
    });
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
    let last = reach(studio.making.state().begun.last().unwrap());
    assert_eq!(last, first, "к первой вернулись");
}

/// Сами не берутся, пока не попросят, и просьба относится к своей маске.
#[test]
fn without_leave_only_the_asked_mask_is_cut_out() {
    let studio = Studio::choosing(|chosen| chosen.objects.cutting.starts_at_once = false);
    studio.makes(MakingProgress::Ready);
    studio.is("waiting");
    let (another, mask) = studio.cuts_another();
    studio.is_heard();
    assert_eq!(studio.begun(), 0);

    let input = json!({ "clip": named(another), "mask": format!("mask:{}", mask.value()) });
    let job = studio.bench.orders(studio.bench.owner, CUT_OUT, input);
    let JobState::Done { result } = studio.bench.ended(job) else {
        panic!("{:?}", studio.bench.job(job).state);
    };
    let parts = result.unwrap()["parts"].clone();
    assert_eq!(parts.as_array().unwrap().len(), 1, "{parts}");
    let own = studio.progress("masks.progress", another);
    assert_eq!(own[0]["state"], "ready");
    assert_eq!(studio.state(), "waiting", "чужую просьба не касается");
}

/// Разрезали клип — предмет у половинок один, и плёнка одна: работа над ней тоже одна, а ход у обеих общий.
#[test]
fn halves_of_a_clip_share_one_film() {
    let studio = Studio::new();
    studio.is("working");
    let before: Vec<ClipId> = studio.clips();
    let half = Time::from_ticks(TICKS_PER_SECOND * 4);
    studio.bench.person(EditorCommand::SplitClips {
        clips: vec![studio.clip],
        at: half,
        links: LinkPolicy::IgnoreLinks,
    });
    let mut now = studio.clips().into_iter();
    let other = now.find(|clip| !before.contains(clip)).unwrap();
    studio.is_heard();
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
    let of_other = studio.progress("masks.progress", other);
    assert_eq!(of_other[0]["state"], "ready");
    let mask = format!("mask:{}", studio.mask_of(other).value());
    let input = json!({ "clip": named(other), "mask": mask });
    let job = studio.bench.orders(studio.bench.owner, CUT_OUT, input);
    let JobState::Done { result } = studio.bench.ended(job) else {
        panic!("{:?}", studio.bench.job(job).state);
    };
    let parts = result.unwrap()["parts"].clone();
    assert_eq!(parts.as_array().unwrap().len(), 2, "{parts}");
}

/// Просили, и не вышло: попыток ровно одна, и сама служба следом не берётся.
#[test]
fn a_failure_after_an_ask_is_left_to_the_person() {
    let studio = Studio::choosing(|chosen| chosen.objects.cutting.starts_at_once = false);
    studio.makes(MakingProgress::Failed(EngineError::NothingToTrack));
    let films = &studio.bench.engine.objects().masks().cutouts;
    let of = FilmOf {
        variant: VariantId::MAIN,
        clip: studio.clip,
        mask: Some(studio.mask),
    };
    // Так же просит и кнопка окна.
    let ask = || {
        let mask = format!("mask:{}", studio.mask.value());
        let input = json!({ "clip": named(studio.clip), "mask": mask });
        let job = studio.bench.orders(studio.bench.owner, CUT_OUT, input);
        films.ask_for(studio.bench.host.project_turn(), of);
        assert!(matches!(studio.bench.ended(job), JobState::Failed { .. }));
        studio.is_heard();
        studio.begun()
    };
    assert_eq!(ask(), 1);
    assert_eq!(ask(), 2);
}

/// Неудача в новом проекте случилась раньше, чем о нём впервые спросили службу: её первый круг неудачу не стирает, и человек её видит.
#[test]
fn a_failure_before_the_first_round_about_a_new_project_is_kept() {
    let studio = Studio::choosing(|chosen| chosen.objects.cutting.starts_at_once = false);
    studio.is("waiting");
    // Поток служб встаёт со снимком прежнего проекта в руках.
    let round = studio.bench.holds_next_settings_read();
    let (_, film, _) = cut_film();
    studio.bench.host.open(Opened::new(film)).unwrap();
    studio.makes(MakingProgress::Failed(EngineError::NothingToTrack));
    // Номера в таком же монтаже те же.
    let job = studio.asks();
    assert!(matches!(studio.bench.ended(job), JobState::Failed { .. }));
    round.open();
    studio.is_asked_again();
    assert_eq!(studio.state(), "failed");
}

/// Настройку сменили и открыли монтаж, пока поток служб был посреди круга. Прежняя настройка новому монтажу не указ: иначе маску вырезали бы
/// сами вопреки только что выбранному.
#[test]
fn a_film_opened_mid_round_is_not_read_with_former_settings() {
    let table = Table::set(&CacheGates::default());
    let round = table.bench.holds_next_settings_read();
    table
        .bench
        .chosen
        .lock()
        .unwrap()
        .objects
        .cutting
        .starts_at_once = false;
    let studio = table.opens_the_film();
    round.open();
    studio.is_heard();
    assert_eq!(studio.begun(), 0);
}

/// Не вышло — причину слышит и программа, а сами второй раз не берутся. Просят снова — берутся.
#[test]
fn a_failure_is_told_and_not_repeated_by_itself() {
    let studio = Studio::new();
    studio.makes(MakingProgress::Failed(EngineError::NothingToTrack));
    studio.is("failed");
    let told = studio.progress("masks.progress", studio.clip);
    assert_eq!(told[0]["refusal"]["details"]["why"], "nothing_to_track");
    let begun = studio.begun();
    studio.is_heard();
    assert_eq!(studio.begun(), begun, "неудачу повторяют");
    studio.makes(MakingProgress::Ready);
    studio.bench.engine.afresh().service(CUT_OUT);
    studio.is("ready");
}

/// Просьба и собственный почин службы — одно дело: пока о плёнке просят, сама служба за неё не берётся, а начатое своё бросает. Просьбу сняли — берётся снова, и ждать
/// новой перемены для этого не нужно.
#[test]
fn an_ask_takes_the_place_of_the_own_deed() {
    let studio = Studio::new();
    studio.is("working");
    let owner = studio.bench.owner;
    let job = studio.asks();
    studio.until("одной работы", || {
        let state = studio.bench.job(job).state;
        matches!(state, JobState::Running { .. }) && studio.begun() == 2
    });
    assert_eq!(studio.making.state().cutting.len(), 1);
    studio.is_asked_again();
    assert_eq!(studio.begun(), 2, "вторая работа о том же");
    let session = studio.bench.host.session();
    session.cancel_job(owner, job).unwrap();
    studio.bench.ended(job);
    studio.until("своего почина", || studio.begun() == 3);
}

/// Человек остановил одну из половинок клипа. Плёнка у них общая, и считать её продолжать незачем.
#[test]
fn a_stop_is_about_the_film_and_not_one_of_its_masks() {
    let studio = Studio::new();
    studio.is("working");
    let before = studio.clips();
    studio.bench.person(EditorCommand::SplitClips {
        clips: vec![studio.clip],
        at: Time::from_ticks(TICKS_PER_SECOND * 4),
        links: LinkPolicy::IgnoreLinks,
    });
    studio.is_heard();
    let mut now = studio.clips().into_iter();
    let other = now.find(|clip| !before.contains(clip)).unwrap();
    let films = &studio.bench.engine.objects().masks().cutouts;
    let of = |clip| FilmOf {
        variant: VariantId::MAIN,
        clip,
        mask: Some(studio.mask_of(clip)),
    };
    let job = studio.asks();
    films.take_back(studio.bench.host.project_turn(), of(studio.clip));
    let session = studio.bench.host.session();
    session.cancel_job(studio.bench.owner, job).unwrap();
    studio.bench.ended(job);
    studio.until("тишины", || !studio.is_cutting());
    let begun = studio.begun();
    studio.is_heard();
    assert_eq!(studio.begun(), begun);
    assert_eq!(studio.state(), "waiting");
    let of_other = studio.progress("masks.progress", other);
    assert_eq!(of_other[0]["state"], "waiting");
    films.ask_for(studio.bench.host.project_turn(), of(other));
    studio.is_heard();
    assert!(studio.is_cutting(), "попросили о любой из них");
}

/// Не вышло, и клип выключили, а потом включили обратно. Причина за это время не забылась: «0 %» навсегда хуже отказа, с которым можно попробовать снова.
#[test]
fn a_failure_is_remembered_while_the_clip_is_off() {
    let studio = Studio::new();
    studio.makes(MakingProgress::Failed(EngineError::NothingToTrack));
    studio.is("failed");
    // О неудаче говорят чуть раньше, чем кончается работа. Правка, вышедшая в этот миг, сделала бы её устаревшей, а за устаревшее берутся снова.
    studio.bench.quiet(CUT_OUT);
    let begun = studio.begun();
    let turn = |enabled| {
        studio.bench.person(EditorCommand::SetClipsEnabled {
            clips: vec![studio.clip],
            enabled,
            links: LinkPolicy::IgnoreLinks,
        });
        studio.is_heard();
    };
    turn(false);
    assert_eq!(studio.state(), "waiting");
    turn(true);
    let told = studio.progress("masks.progress", studio.clip);
    assert_eq!(told[0]["state"], "failed", "{told}");
    assert_eq!(told[0]["refusal"]["details"]["why"], "nothing_to_track");
    assert_eq!(studio.begun(), begun, "сама не повторяет");
    studio.makes(MakingProgress::Ready);
    let job = studio.asks();
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    studio.is("ready");
    // Прежняя неудача кончилась вместе с новой попыткой, и о готовой маске по ней не судят.
    turn(false);
    turn(true);
    studio.is("ready");
}

/// Показ не прочёл кадр готовой маски. Плёнку сверяют целиком и считают испорченное заново, сколько бы раз на тот же кадр ни наткнулись, пока чинят. А если портится она снова
/// и снова, дело в диске: дальше решает человек.
#[test]
fn a_film_the_show_could_not_read_is_checked_and_mended() {
    let studio = Studio::new();
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
    let films = &studio.bench.engine.objects().masks().cutouts;
    let project = studio.bench.host.everywhere().project;
    let suspect = || {
        let is_new = films.suspect(project, VariantId::MAIN, &[studio.clip].into());
        studio.bench.engine.afresh().ask_again();
        is_new
    };
    for _ in 0..3 {
        studio.makes(MakingProgress::Working(0.5));
        assert!(suspect());
        studio.is("working");
        // О ходе говорят раньше, чем берутся за кадры.
        studio.until("сверки", || studio.is_cutting());
        let how = studio.making.state().cutting[0].1;
        assert_eq!(how.check, Check::EveryFrame);
        assert!(!suspect(), "её уже чинят");
        studio.makes(MakingProgress::Ready);
        studio.is("ready");
        studio.is_heard();
    }
    let begun = studio.begun();
    assert!(suspect());
    studio.is("failed");
    let told = studio.progress("masks.progress", studio.clip);
    assert_eq!(told[0]["refusal"]["details"]["why"], "film_damaged");
    studio.is_heard();
    assert_eq!(studio.begun(), begun);
    let job = studio.asks();
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    studio.is("ready");
    studio.is_heard();
    assert!(suspect(), "после просьбы чинят снова");
    studio.until("новой сверки", || studio.begun() > begun + 2);
    studio.is("ready");
}

/// Кеш очистили, пока маску считали. Стирать ждут только, пока её отпустят, и во время очистки в неё не пишут, а потом начинают сначала: иначе «готово» сказали бы о файле, которого
/// нет. И о готовом, которое стёрли, больше так не говорят.
#[test]
fn a_cleared_shelf_begins_the_film_anew() {
    let gates = CacheGates::default();
    let studio = Studio::beside(&gates, |_| ());
    studio.is("working");
    studio.until("вырезания", || studio.is_cutting());
    gates.clears(&[CacheKind::Cutouts], || {
        studio.until("отпущенной плёнки", || !studio.is_cutting());
        std::thread::sleep(Duration::from_millis(30));
        assert!(!studio.is_cutting(), "пишут туда, где стирают");
    });
    studio.until("нового начала", || studio.is_cutting());
    assert_eq!(studio.begun(), 2);
    studio.makes(MakingProgress::Ready);
    studio.is("ready");

    studio.makes(MakingProgress::Working(0.5));
    gates.clears(&[CacheKind::Cutouts], || ());
    assert_ne!(studio.state(), "ready");
    // Так о стёртом говорит тот, кто очищал.
    studio.bench.engine.afresh().all();
    studio.is("working");
}

/// Очистка успела между последним кадром и словом «готово»: файла уже нет, и маску считают снова.
#[test]
fn a_film_is_ready_only_while_it_lies_on_the_shelf() {
    let gates = CacheGates::default();
    let counted = Arc::<AtomicUsize>::default();
    let (cleared, own) = (gates.clone(), counted.clone());
    let nobody = fake::masks(&FakeMaskMaking::default());
    let cutter = MaskTools::cut_by(nobody, move |_| {
        if own.fetch_add(1, Ordering::SeqCst) == 1 {
            cleared.clears(&[CacheKind::Cutouts], || ());
        }
        Ok(())
    });
    let bench = Bench::with(|tools| {
        tools.objects = Objects::new(ObjectMeans::default().masked_by(cutter), &gates);
        tools.models = fake::models_for_masks();
    });
    let (scene, film, _) = cut_film();
    bench.host.open(Opened::new(film)).unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let input = json!({ "clip": named(scene.clip) });
        let told = bench.reads(bench.owner, "masks.progress", input).unwrap();
        if told[0]["state"] == "ready" {
            break;
        }
        assert!(Instant::now() < deadline, "{told}");
        std::thread::sleep(Duration::from_millis(1));
    }
    // У маски два показа, и оба посчитали дважды.
    assert_eq!(counted.load(Ordering::SeqCst), 4);
}

/// Сети пропали с диска, и маска ждёт. Скачали снова — берутся сами: прежний отказ был не о маске.
#[test]
fn networks_that_came_back_are_used_at_once() {
    let making = FakeMaskMaking::default();
    let library = fake::library_for_masks();
    let shelf = ModelShelf::new(Arc::new(library.clone()));
    shelf.look_at_all();
    let networks = ["edgetam", "vitmatte-small-composition-1k"];
    // Память ещё верит, что сети на месте.
    let put = |now| networks.iter().for_each(|model| library.put(model, now));
    put(Presence::Absent);
    let own = shelf.clone();
    let bench = Bench::with(|tools| {
        tools.objects = tools.objects.clone().masked_by(fake::masks(&making));
        tools.models = own;
    });
    let (scene, film, _) = cut_film();
    bench.host.open(Opened::new(film)).unwrap();
    let is = |wanted: &str| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let input = json!({ "clip": named(scene.clip) });
            let told = bench.reads(bench.owner, "masks.progress", input).unwrap();
            if told[0]["state"] == wanted {
                return;
            }
            assert!(Instant::now() < deadline, "{told} вместо {wanted}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    is("waiting");
    put(Presence::Ready);
    shelf.look_at_all();
    bench.person(EditorCommand::AddMarker { at: Time::ZERO });
    is("working");
}

/// Видеокарты нет: сама служба не обещает взяться вот-вот, а просьба говорит почему.
#[test]
fn without_a_card_nothing_is_promised() {
    let bench = Bench::with(|tools| tools.models = fake::models_for_masks());
    let (scene, film, mask) = cut_film();
    bench.host.open(Opened::new(film)).unwrap();
    let state = || {
        let input = json!({ "clip": named(scene.clip) });
        let told = bench.reads(bench.owner, "masks.progress", input).unwrap();
        told[0]["state"].as_str().unwrap_or_default().to_owned()
    };
    let deadline = Instant::now() + PATIENCE;
    while state() != "waiting" {
        assert!(Instant::now() < deadline, "{} навсегда", state());
        std::thread::sleep(Duration::from_millis(1));
    }
    let input = json!({ "clip": named(scene.clip), "mask": format!("mask:{}", mask.value()) });
    let job = bench.orders(bench.owner, CUT_OUT, input);
    let JobState::Failed { refusal } = bench.ended(job) else {
        panic!("{:?}", bench.job(job).state);
    };
    assert_eq!(reason(&refusal), "engine.not_available_here");
}

/// Дел впрок может быть много, а берутся за одно. Составляют поручение только ему: на большом монтаже искать клип для каждой маски после каждой правки было бы заметно.
#[test]
fn an_errand_is_made_only_for_the_mask_to_cut() {
    let studio = Studio::new();
    studio.cuts_another();
    let craft = CutOut::alone();
    let open = studio.bench.host.everywhere();
    let settings = studio.bench.chosen.lock().unwrap().clone();
    let memory = studio.bench.engine.works.tools().memory();
    let mut wanted = craft.wanted(&Situation {
        open: &open,
        settings: &settings,
        memory: &memory,
    });
    assert_eq!((wanted.len(), craft.composed()), (2, 0));
    (wanted.remove(0).order)();
    assert_eq!(craft.composed(), 1);
}

/// Велели вырезать и остановили: сама служба за эту маску больше не берётся, пока не попросят снова.
#[test]
fn a_stopped_mask_waits_to_be_asked() {
    let studio = Studio::new();
    studio.is("working");
    let films = &studio.bench.engine.objects().masks().cutouts;
    let of = FilmOf {
        variant: VariantId::MAIN,
        clip: studio.clip,
        mask: Some(studio.mask),
    };
    films.take_back(studio.bench.host.project_turn(), of);
    studio.is_heard();
    studio.until("тишины", || !studio.is_cutting());
    studio.is("waiting");
    films.ask_for(studio.bench.host.project_turn(), of);
    studio.edits_beside();
    studio.until("новой попытки", || studio.is_cutting());
    let project = studio.bench.host.everywhere().project;
    assert!(matches!(
        films.state_of(project, of),
        Some(FilmState::Working(_))
    ));
}

/// Без нейросети не берутся, а просьба говорит, какой не хватает.
#[test]
fn without_networks_nothing_begins() {
    let making = FakeMaskMaking::default();
    let bench = Bench::with(|tools| {
        tools.objects = tools.objects.clone().masked_by(fake::masks(&making));
    });
    let (scene, film, mask) = cut_film();
    bench.host.open(Opened::new(film)).unwrap();
    let input = json!({ "clip": named(scene.clip), "mask": format!("mask:{}", mask.value()) });
    let job = bench.orders(bench.owner, CUT_OUT, input);
    let JobState::Failed { refusal } = bench.ended(job) else {
        panic!("{:?}", bench.job(job).state);
    };
    assert_eq!(reason(&refusal), "masks.model_absent");
    assert_eq!(refusal.details["model"], HOLDER);
    // Просьба о недостающем готова: её остаётся послать.
    let networks = ["edgetam", "vitmatte-small-composition-1k"];
    assert_eq!(refusal.details["fetch"], json!({ "models": networks }));
    assert!(refusal.details["bytes"].as_u64().unwrap() > 0);
    assert!(making.state().begun.is_empty());
}

/// Маску, которой никто не показывает, не режут, и просьба объясняет почему.
#[test]
fn a_mask_nobody_shows_is_left_alone() {
    let studio = Studio::new();
    studio.is("working");
    studio.bench.person(EditorCommand::SetClipsEnabled {
        clips: vec![studio.clip],
        enabled: false,
        links: LinkPolicy::IgnoreLinks,
    });
    studio.until("тишины", || !studio.is_cutting());
    studio.is("waiting");
    let input = json!({
        "clip": named(studio.clip),
        "mask": format!("mask:{}", studio.mask.value()),
    });
    let refusal = studio.bench.acts(studio.bench.owner, CUT_OUT, input);
    assert_eq!(reason(&refusal.unwrap_err()), "masks.not_shown");
}

/// Что проходит перед поверхностью, узнают тоже сами, а причину неудачи слышит и программа.
#[test]
fn a_surface_is_studied_without_being_asked() {
    let studio = Studio::new();
    let state = || studio.progress("tracking.surface.progress", studio.title);
    studio.until("накидки", || state()[0]["state"] == "ready");
    assert_eq!(state()[0].get("mask"), None);
    assert_eq!(
        studio.progress("tracking.surface.progress", studio.clip),
        json!([]),
        "на поверхности он не лежит"
    );
    let failure = EngineError::SurfaceChanges;
    studio.making.state().veil_progress = Some(MakingProgress::Failed(failure));
    studio.bench.engine.afresh().service(COVER);
    studio.until("неудачи", || state()[0]["state"] == "failed");
    assert_eq!(state()[0]["refusal"]["details"]["why"], "surface_changes");
    let input = json!({ "clip": named(studio.clip) });
    let refusal = studio.bench.acts(studio.bench.owner, COVER, input);
    assert_eq!(reason(&refusal.unwrap_err()), "tracking.nothing_to_cover");
}

/// Вырезать начали для ветки, которую потом убрали. Главной та же маска нужна по-прежнему.
#[test]
fn a_mask_outlives_the_branch_it_began_for() {
    let studio = Studio::choosing(|chosen| chosen.objects.cutting.starts_at_once = false);
    let aside = studio.bench.branch("Aside");
    // Первой берутся за ветку, на которую смотрят.
    studio.bench.goes_to(aside);
    let starts = |chosen: &mut Chosen| chosen.objects.cutting.starts_at_once = true;
    starts(&mut studio.bench.chosen.lock().unwrap());
    studio.bench.engine.afresh().ask_again();
    studio.until("вырезания", || studio.is_cutting());
    studio.bench.goes_to(VariantId::MAIN);
    studio.bench.removes(aside);
    studio.until("вырезания для главной", || {
        studio.begun() == 2 && studio.is_cutting()
    });
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
}

/// Карта появилась, пока службе в ней отказывали: отказ записан позже, чем о карте сказали. Второй раз не скажут, а маска и накидка всё равно начнутся.
#[test]
fn a_card_that_comes_in_the_middle_of_a_refusal_is_not_missed() {
    for refused in [CUT_OUT, COVER] {
        let making = FakeMaskMaking::default();
        fake::make_at_once(&making);
        let refusing = fake::Gate::default();
        let bench = Bench::with(|tools| {
            let (mut cutter, mut coverer) = (fake::cutter(&making), fake::coverer(&making));
            if refused == CUT_OUT {
                cutter = fake::refused_once(cutter, &refusing);
            } else {
                coverer = fake::refused_once(coverer, &refusing);
            }
            let masks = MaskTools::made_by(cutter, coverer);
            let means = ObjectMeans::default().masked_by(masks);
            tools.objects = Objects::new(means, &CacheGates::default());
            tools.models = fake::models_for_masks();
        });
        let (scene, film, _) = cut_film();
        bench.host.open(Opened::new(film)).unwrap();
        refusing.wait_for_work();
        bench.engine.objects().card_is_here();
        bench.engine.afresh().all();
        refusing.open();
        let (query, clip) = if refused == CUT_OUT {
            ("masks.progress", scene.clip)
        } else {
            ("tracking.surface.progress", scene.title)
        };
        let deadline = Instant::now() + PATIENCE;
        loop {
            let input = json!({ "clip": named(clip) });
            let told = bench.reads(bench.owner, query, input).unwrap();
            if told[0]["state"] == "ready" {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{refused}: о карте забыли, {told}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Ролик заменили, пока по нему считали. Это не неудача маски или накидки: ролик успокоится, и служба возьмётся за него сама.
#[test]
fn a_film_replaced_meanwhile_is_begun_anew_by_itself() {
    let folder = TempDir::new("masks-replaced");
    for service in [CUT_OUT, COVER] {
        let film = folder.file(&format!("{service}.mp4"));
        std::fs::write(&film, "video").unwrap();
        let studio = Studio::choosing(|chosen| chosen.objects.cutting.starts_at_once = false);
        let media = studio.bench.document().media_sources()[0].id();
        studio.bench.person(EditorCommand::RelinkMediaSource {
            media,
            path: film.to_str().unwrap().to_owned(),
        });
        let answers = |progress: MakingProgress| {
            let mut state = studio.making.state();
            state.progress = Some(progress.clone());
            state.veil_progress = Some(progress);
        };
        answers(MakingProgress::Working(0.5));
        studio
            .bench
            .chosen
            .lock()
            .unwrap()
            .objects
            .cutting
            .starts_at_once = true;
        studio.bench.engine.afresh().all();
        let (query, clip) = if service == CUT_OUT {
            ("masks.progress", studio.clip)
        } else {
            ("tracking.surface.progress", studio.title)
        };
        let state = || studio.progress(query, clip)[0]["state"].clone();
        studio.until("начала", || state() == "working");
        answers(MakingProgress::Failed(EngineError::SourceChanged(
            film.clone(),
        )));
        studio.until("замены", || state() != "working");
        assert_ne!(state(), "failed", "замену приняли за неудачу");
        answers(MakingProgress::Ready);
        std::fs::write(&film, "another video").unwrap();
        studio.until("готового", || state() == "ready");
    }
}

/// Маска и накидка готовы, а файл под тем же именем стал другим видео. Как только служба это увидела, готовыми они больше не зовутся, а новые считают без просьбы.
#[test]
fn ready_films_belong_to_their_own_video_only() {
    let folder = TempDir::new("masks-another-video");
    let film = folder.file("street.mp4");
    std::fs::write(&film, "video").unwrap();
    let studio = Studio::new();
    let source = studio.bench.document().media_sources()[0].clone();
    let media = source.id();
    studio.bench.person(EditorCommand::RelinkMediaSource {
        media,
        path: film.to_str().unwrap().to_owned(),
    });
    let answers = |progress: MakingProgress| {
        let mut state = studio.making.state();
        state.progress = Some(progress.clone());
        state.veil_progress = Some(progress);
    };
    let states = || {
        let cover = studio.progress("tracking.surface.progress", studio.title);
        [json!(studio.state()), cover[0]["state"].clone()]
    };
    answers(MakingProgress::Ready);
    studio.until("готового", || states() == ["ready", "ready"]);
    answers(MakingProgress::Working(0.5));
    std::fs::write(&film, "another video").unwrap();
    let found = FileContent::new(source.streams(), source.duration()).unwrap();
    let found = found.with_frame_size(source.frame_size().unwrap()).unwrap();
    studio.bench.person(EditorCommand::RenewMediaSource {
        media,
        found: Some(found),
    });
    // О ходе рассказывают по последнему кругу службы, и на миг он отстаёт от правки.
    studio.until("замены", || !states().contains(&json!("ready")));
    studio.until("счёта", || states().contains(&json!("working")));
    answers(MakingProgress::Ready);
    studio.until("новых", || states() == ["ready", "ready"]);
}

/// Маска вырезана, а накидка перед титром изучена.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let studio = Studio::new();
    studio.until("вырезания", || studio.is_cutting());
    studio.makes(MakingProgress::Ready);
    studio.is("ready");
    let covered = "tracking.surface.progress";
    studio.until("накидки", || {
        studio.progress(covered, studio.title)[0]["state"] == "ready"
    });
    let mask = json!({ "clip": named(studio.clip) });
    let cover = json!({ "clip": named(studio.title) });
    let reads = [("masks.progress", mask), (covered, cover)];
    for told in switching.switched(&studio.bench, reads) {
        assert_ne!(told[0]["state"], "ready", "{told}");
    }
}
