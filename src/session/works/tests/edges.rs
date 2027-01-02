//! Края кадров: идут раньше остального, возвращают путь камеры на пересчёт и не повторяются тем же форматом.
use super::{
    cache_lab::{Lab, until},
    *,
};
use crate::{
    cache_making::{CacheTask, Stop},
    engine::{
        ahead::frames::WhichFrames,
        format_trials::Verdict,
        steady_making::{SteadyAsk, fake::SteadyProgress},
    },
    model::{knowledge::Told, per_row::Whereabouts, steadiness::Steadiness},
    session::services::ahead::{prepare::PREPARE, turns::Obstacles},
};
use media_engine::{
    films::{FilmFormat, FilmStyle},
    steady::{EdgePart, Steadied},
};

impl Lab {
    /// Монтаж, у клипа которого убирают тряску. Путь уже есть, а краёв для него нет ни одного: кусков их три.
    pub(super) fn shaking() -> (Self, Vec<EdgePart>) {
        let lab = Self::with_a_heavy_film();
        let clip = lab.bench.document().tracks()[0].clips()[0].id();
        let source = lab.folder.path().join("clip.mov");
        let parts = [0, 1, 2].map(|number| EdgePart {
            source: source.clone(),
            profile: None,
            number,
        });
        {
            let mut making = lab.steady.state();
            making.lacking = parts.to_vec();
            let path = Arc::new(Steadied::shifted([0.0; 2], 1.2, None));
            making.progress = Some(SteadyProgress::Ready(path));
        }
        lab.bench.person(EditorCommand::SetClipSteadiness {
            clip,
            steadiness: Some(Steadiness::default()),
        });
        until("пути без краёв", || lab.lacking() == parts);
        // Документ узнаёт о пути позже движка. Покажи окно монтаж раньше этого — он так и остался бы собранным без пути: второй раз окно здесь не показывают.
        until("пути камеры в документе", || {
            lab.knows_the_path()
        });
        (lab, parts.to_vec())
    }

    /// Знает ли путь камеры сам документ: с ним монтаж и собирают.
    fn knows_the_path(&self) -> bool {
        let open = self.bench.host.everywhere();
        let own = &open.documents[0];
        let ask = SteadyAsk::all_of(&own.document).remove(0);
        let told = own.knowledge.steady_pictures().told(&ask.question);
        matches!(told, Told::Exact(Some(_)))
    }

    pub(super) fn lacking(&self) -> Vec<EdgePart> {
        self.bench.engine.objects().steady().lacking_edges()
    }

    /// Окно показывает этот монтаж. Сначала говорят, что показывает, а планы — потом: узнай служба о планах раньше, она успела бы взяться за замер файла, который идёт после краёв.
    fn is_on_screen(&self) {
        self.meets(Obstacles {
            shows: Some(self.bench.host.everywhere().project),
            ..Default::default()
        });
        self.shows();
    }

    /// Помощник дописал кусок, и на диске его больше не хватает.
    fn fills(&self, part: &EdgePart) {
        self.steady.state().lacking.retain(|own| own != part);
        self.ends(Ok(()));
    }

    /// Таким по счёту делом помощник пробует формат, и формат годен: виноват был кусок.
    fn finds_hevc_good(&self, number: usize) {
        let trial = CacheTask::Trial {
            format: FilmFormat::Hevc,
        };
        assert_eq!(self.waits_for(number), trial);
        let works = media_engine::films::FilmTrial {
            frame_bytes: 1,
            write: Duration::from_millis(1),
            read: Duration::from_millis(1),
        };
        let trials = self.trials_of_helper();
        trials
            .record(FilmFormat::Hevc, Verdict::Works(works))
            .unwrap();
        self.ends(Ok(()));
    }

    fn told_of_edges(&self) -> Value {
        let told = self.counts_of_now().into_iter();
        let mut edges = told.filter(|line| line["what"] == "edges");
        edges.next().unwrap()
    }
}

pub(super) fn task(part: &EdgePart, format: FilmFormat) -> CacheTask {
    let style = FilmStyle {
        format,
        ..FilmStyle::default()
    };
    CacheTask::edges(part, style)
}

/// Окна нет — сами не берутся. Есть — края идут раньше лёгких копий, даже когда кеш полон, а легли все — путь считают заново.
#[test]
fn edges_go_first_and_bring_a_better_path() {
    let (lab, parts) = Lab::shaking();
    lab.attention.stir();
    lab.stays_with(0);
    let asked = lab.steady.state().asked.len();
    lab.fills_cache(true);
    lab.is_on_screen();
    for (number, part) in (1..).zip(&parts) {
        assert_eq!(lab.waits_for(number), task(part, FilmFormat::Hevc));
        let told = json!({ "what": "edges", "ready": number - 1, "missing": 4 - number, "failed": 0, "unmeasured": 0 });
        assert_eq!(lab.told_of_edges(), told);
        assert_eq!(lab.steady.state().asked.len(), asked, "пришли ещё не все");
        lab.fills(part);
    }
    until("нового пути", || {
        lab.steady.state().asked.len() > asked
    });
    until("конца краёв", || lab.lacking().is_empty());
    lab.stays_with(3);
    lab.fills_cache(false);
    assert!(matches!(lab.waits_for(4), CacheTask::WeighFile { .. }));
}

/// Кусок не вышел: пробуют формат, и годен он — значит, дело в куске, и второй раз тем же его не пишут. Остальные куски при этом не ждут.
#[test]
fn a_part_that_failed_is_written_again_only_by_another_format() {
    let (lab, parts) = Lab::shaking();
    lab.is_on_screen();
    lab.waits_for(1);
    lab.fails();
    lab.finds_hevc_good(2);
    assert_eq!(lab.waits_for(3), task(&parts[1], FilmFormat::Hevc));
    assert_eq!(lab.told_of_edges()["failed"], 1);
    lab.fills(&parts[1]);
    assert_eq!(lab.waits_for(4), task(&parts[2], FilmFormat::Hevc));

    // Формат выбрали другой: пробуют и тот кусок, который не дался.
    lab.bench.chosen.lock().unwrap().ahead.format = Some(FilmFormat::Av1);
    lab.fills(&parts[2]);
    assert_eq!(lab.waits_for(5), task(&parts[0], FilmFormat::Av1));
}

/// Край файла не вышел, и тем же форматом его больше не пишут. Файл переписали — тот же край просят у помощника ещё раз: дело называется по-новому, и прежняя неудача не о нём.
#[test]
fn edges_of_a_rewritten_file_are_ordered_again() {
    let (lab, parts) = Lab::shaking();
    let file = &parts[0].source;
    let lost = task(&parts[0], FilmFormat::Hevc);
    let orders = || {
        let maker = lab.maker.state();
        maker.started.iter().filter(|task| **task == lost).count()
    };
    lab.is_on_screen();
    assert_eq!(lab.waits_for(1), lost);
    lab.fails();
    lab.finds_hevc_good(2);
    for (number, part) in [(3, &parts[1]), (4, &parts[2])] {
        assert_eq!(lab.waits_for(number), task(part, FilmFormat::Hevc));
        lab.fills(part);
    }
    // Остальное помощник доделал: начатое шло бы раньше края.
    assert!(matches!(lab.waits_for(5), CacheTask::WeighFile { .. }));
    lab.fails();
    lab.stays_with(5);
    assert_eq!(orders(), 1);
    let pages = lab.bench.engine.pages();
    until("первого взгляда", || {
        matches!(pages.whereabouts(file), Whereabouts::At(_))
    });
    std::fs::write(file, "another film").unwrap();
    // Пока путь камеры по новому файлу считают, каких краёв не хватает, неизвестно, и замер может успеть раньше.
    if lab.waits_for(6) != lost {
        lab.fails();
    }
    until("края нового файла", || orders() == 2);
}

/// Файл переписали, пока помощник возился с прежним, и прежнего он не осилил. К новому этот отказ не относится: тот же край делают ещё раз.
#[test]
fn a_late_refusal_says_nothing_of_the_new_file() {
    let (lab, parts) = Lab::shaking();
    let first = task(&parts[0], FilmFormat::Hevc);
    lab.bench.orders(lab.bench.owner, PREPARE, json!({}));
    assert_eq!(lab.waits_for(1), first);
    lab.rewrites(&parts[0].source);
    lab.fails();
    assert_eq!(lab.waits_for(2), first);
    let failed = || lab.known().edges.tally(&parts, &parts).failed;
    assert_eq!(failed(), 0);
    // А теперь не дался и новый.
    lab.fails();
    assert_eq!(lab.waits_for(3), task(&parts[1], FilmFormat::Hevc));
    assert_eq!(failed(), 1);
}

/// Тряску убирать передумали: начатый кусок бросают. А просьба человека проверить форматы важнее и начатого, и ждущего.
#[test]
fn an_edge_nobody_needs_is_dropped() {
    let (lab, parts) = Lab::shaking();
    lab.is_on_screen();
    lab.waits_for(1);
    let clip = lab.bench.document().tracks()[0].clips()[0].id();
    lab.bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: None,
    });
    until("конца ненужного", || {
        lab.maker.state().dropped == 1
    });
    assert!(lab.lacking().is_empty(), "{parts:?}");
}

/// Программа просит приготовить монтаж, и окна для этого не нужно. Чего нет на диске, готовым не называют, что бы ни сказал помощник.
#[test]
fn a_program_gets_the_edges_too() {
    let (lab, parts) = Lab::shaking();
    let engineer = lab
        .bench
        .guest("engineer", &[Right::Engineering, Right::ReadProject]);
    let job = lab.bench.orders(engineer, PREPARE, json!({}));
    for (number, part) in (1..).zip(&parts) {
        assert_eq!(lab.waits_for(number), task(part, FilmFormat::Hevc));
        lab.ends(Ok(()));
    }
    assert!(matches!(lab.waits_for(4), CacheTask::WeighFile { .. }));
    lab.ends(Err(Stop::from("No such file".to_owned())));
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("подготовка не кончилась");
    };
    let edges = json!({ "what": "edges", "ready": 0, "missing": 3, "failed": 0, "unmeasured": 0 });
    assert_eq!(result.unwrap()["prepared"][0], edges);
}

/// Просят кадры отрезка — края готовят только тем клипам, которые в нём видны, и раньше самих кадров: без них кадр вышел бы ближе, чем на экспорте.
#[test]
fn a_range_takes_the_edges_of_its_own_clips() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    let (first, last) = {
        let document = lab.bench.document();
        let clips = document.tracks()[0].clips();
        (clips[0].id(), clips[2].id())
    };
    for clip in [first, last] {
        lab.bench.person(EditorCommand::SetClipSteadiness {
            clip,
            steadiness: Some(Steadiness::default()),
        });
    }
    let engineer = lab.bench.guest("engineer", &[Right::Engineering]);
    let input = json!({ "frames": { "range": { "start": "1s", "end": "2s" } } });
    let job = lab.bench.orders(engineer, PREPARE, input);
    let own = EdgePart {
        source: lab.folder.path().join("street.mp4"),
        profile: None,
        number: 0,
    };
    assert_eq!(lab.waits_for(1), task(&own, FilmFormat::Hevc));
    lab.ends(Ok(()));
    lab.film_at(2);
    lab.ends(Ok(()));
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("просьба не кончилась");
    };
    let told = result.unwrap()["prepared"].as_array().unwrap().clone();
    let whats: Vec<_> = told
        .iter()
        .filter_map(|line| line["what"].as_str())
        .collect();
    assert_eq!((whats[0], whats.last()), ("edges", Some(&"frames")));
    lab.stays_with(2);
}
