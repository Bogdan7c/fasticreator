//! Пробы форматов и своей записи: одна рука, один кодер на всю программу, и показ с экспортом впереди них.
use super::{
    cache_lab::{Lab, until},
    card::still,
    *,
};
use crate::{
    cache_making::{CacheTask, Stop},
    engine::{
        format_trials::Verdict,
        helper_channel::HelperFailure,
        recipe_check::{self, Answer},
        refusal::EngineRefusal,
    },
    session::services::ahead::{
        films::Tried,
        measure::{FORMATS, MEASURE},
        tries::TRY,
    },
    workspace::ProxySettings,
};
use media_engine::films::{FilmCoder, FilmFormat, FilmTrial};

const TRIAL: FilmTrial = FilmTrial {
    frame_bytes: 170_000,
    write: Duration::from_millis(4),
    read: Duration::from_millis(2),
};

impl Lab {
    /// Помощник записал числа и вышел.
    fn works(&self, format: FilmFormat) {
        self.trials_of_helper()
            .remember(format, Verdict::Works(TRIAL));
        self.ends(Ok(()));
    }

    /// Кодер отказал. Помощник это видел, записал и вышел: свою работу он сделал.
    fn refuses(&self, format: FilmFormat) {
        self.trials_of_helper().remember(format, Verdict::Fails);
        self.ends(Ok(()));
    }

    /// Что о формате узнает следующий запуск программы.
    fn verdict_on_disk(&self, format: FilmFormat) -> Option<Verdict> {
        self.trials_of_helper().of(format)
    }
}

fn trial(format: FilmFormat) -> CacheTask {
    CacheTask::Trial { format }
}

/// Просили о двух форматах: один дался, другой нет. И то и другое — итог, и узнают о нём отовсюду сразу.
#[test]
fn the_card_is_measured_format_by_format() {
    let lab = Lab::new();
    let input = json!({ "formats": ["hevc", "av1"] });
    let job = lab.bench.orders(lab.bench.owner, MEASURE, input);
    assert_eq!(lab.waits_for(1), trial(FilmFormat::Hevc));
    let films = lab.bench.engine.ahead().films.clone();
    let shown = films.measuring().unwrap();
    assert_eq!((shown.format, shown.left), (Some(FilmFormat::Hevc), 2));
    lab.refuses(FilmFormat::Hevc);
    assert_eq!(lab.waits_for(2), trial(FilmFormat::Av1));
    lab.works(FilmFormat::Av1);
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("проба не кончилась");
    };
    let told = result.unwrap()["formats"].clone();
    assert_eq!(told[0]["state"], "fails");
    assert_eq!(
        (&told[1]["state"], &told[1]["read_ms"]),
        (&json!("works"), &json!(2.0))
    );
    assert_eq!(films.measuring(), None);
    assert_eq!(films.trials().unwrap().best(), FilmFormat::Av1);
    let listed = lab.reads(FORMATS);
    assert_eq!(listed.len(), FilmFormat::ALL.len());
    let best: Vec<_> = listed.iter().filter(|own| own["is_best"] == true).collect();
    assert_eq!(best[0]["format"], "av1");
    assert_eq!(lab.started(), 2);
}

/// Помощник погиб посреди пробы, а на втором формате кончился диск. О форматах это не говорит ничего: приговора нет ни здесь, ни на диске, и выбор прежний. Сорвалось всё —
/// работа так и говорит.
#[test]
fn a_broken_trial_condemns_nothing() {
    let lab = Lab::new();
    let input = json!({ "formats": ["hevc", "av1", "h264"] });
    let job = lab.bench.orders(lab.bench.owner, MEASURE, input);
    lab.waits_for(1);
    lab.fails();
    lab.waits_for(2);
    lab.ends(Err(Stop::Failed(EngineRefusal::NotWritten.into())));
    lab.waits_for(3);
    lab.works(FilmFormat::H264);
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("один формат ответил, и это итог");
    };
    let told = result.unwrap()["formats"].clone();
    for (place, state) in ["untried", "untried", "works"].into_iter().enumerate() {
        assert_eq!(told[place]["state"], state);
        assert_eq!(told[place]["check_broke"] == true, place < 2);
    }
    let films = lab.bench.engine.ahead().films.clone();
    assert_eq!(films.trials().unwrap().best(), FilmFormat::Hevc);
    for format in [FilmFormat::Hevc, FilmFormat::Av1] {
        assert_eq!(lab.verdict_on_disk(format), None);
    }

    let again = json!({ "formats": ["hevc"] });
    let job = lab.bench.orders(lab.bench.owner, MEASURE, again);
    lab.waits_for(4);
    lab.ends(Err(Stop::Failed(EngineRefusal::NotWritten.into())));
    let JobState::Failed { refusal } = lab.bench.ended(job) else {
        panic!("ответа нет ни одного");
    };
    assert_eq!(reason(&refusal), reasons::TRIAL_BROKE);
    assert_eq!(refusal.details["why"], "not_written");
}

/// Прежний ответ о формате новая сорванная проба не отменяет.
#[test]
fn a_broken_trial_leaves_the_former_answer() {
    let lab = Lab::new();
    for is_broken in [false, true] {
        let input = json!({ "formats": ["hevc"] });
        let job = lab.bench.orders(lab.bench.owner, MEASURE, input);
        lab.waits_for(1 + usize::from(is_broken));
        if is_broken {
            lab.fails();
        } else {
            lab.works(FilmFormat::Hevc);
        }
        lab.bench.ended(job);
    }
    let known = lab.bench.engine.ahead().films.trials().unwrap();
    assert_eq!(known.of(FilmFormat::Hevc), Some(Verdict::Works(TRIAL)));
    assert_eq!(
        lab.verdict_on_disk(FilmFormat::Hevc),
        Some(Verdict::Works(TRIAL))
    );
}

/// Чужой программе нужно право мерить редактор, а незнакомое имя называют сразу.
#[test]
fn measuring_needs_its_right_and_known_names() {
    let lab = Lab::new();
    let guest = lab.bench.guest("reader", &[Right::ReadProject]);
    for action in [MEASURE, TRY] {
        let refused = lab.bench.acts(guest, action, json!({})).unwrap_err();
        assert_eq!(refused.missing_right, Some(Right::Engineering), "{action}");
    }
    let engineer = lab.bench.guest("engineer", &[Right::Engineering]);
    let input = json!({ "formats": ["hevc", "betamax"] });
    let refused = lab.bench.acts(engineer, MEASURE, input).unwrap_err();
    assert_eq!(refused.field.unwrap().to_string(), "formats[1]");
    assert_eq!(lab.started(), 0);
}

/// Показ начался посреди пробы: помощник стоит, и работа на паузе. Кончился — продолжают с того же места.
#[test]
fn a_show_makes_the_helper_stand_still() {
    let lab = Lab::new();
    let job = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    lab.waits_for(1);
    assert!(!lab.maker.state().is_held);
    lab.attention.watch(attention::Sight {
        is_playing: true,
        ..still()
    });
    let is_paused = |state: &JobState| *state == JobState::Paused;
    lab.bench.wait(job, "паузы", is_paused);
    assert!(lab.maker.state().is_held);
    lab.attention.watch(still());
    lab.bench.wait(job, "хода", is_running);
    until("помощник пошёл", || !lab.maker.state().is_held);
    assert_eq!((lab.started(), lab.maker.state().dropped), (1, 0));
}

/// Видео заказали посреди пробы. Помощника закрывают раньше, чем начнут видео, а пробу начинают заново, когда оно записано: второго кодера рядом не бывает ни на миг.
#[test]
fn an_export_never_meets_the_helper() {
    let lab = Lab::new();
    let job = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    lab.waits_for(1);
    assert!(lab.desk.borrow_coder().is_none(), "кодер у помощника");
    let video = lab.orders_a_video();
    until("помощник ушёл", || {
        lab.maker.state().dropped == 1
    });
    assert!(lab.desk.borrow_coder().is_none(), "кодер ждёт видео");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(lab.started(), 1, "пока видео не записано, проба ждёт");
    assert!(!lab.bench.job(job).state.is_over());
    lab.desk.queue().cancel(video);
    lab.attention.stir();
    lab.waits_for(2);
    lab.fails();
    assert!(matches!(lab.bench.ended(job), JobState::Failed { .. }));
    assert!(lab.exports.script().started.is_empty());
}

/// Формат, которым не записалось, пробуют сами, один раз и даже без проекта. Не дался — автоматика возьмёт другой.
#[test]
fn a_suspected_format_is_tried_without_being_asked() {
    let lab = Lab::new();
    let films = lab.bench.engine.ahead().films.clone();
    films.suspect(FilmFormat::Hevc);
    assert!(films.is_in_doubt());
    assert_eq!(lab.waits_for(1), trial(FilmFormat::Hevc));
    lab.refuses(FilmFormat::Hevc);
    until("ответа", || !films.is_in_doubt());
    assert_eq!(films.trials().unwrap().best(), FilmFormat::Av1);
    films.suspect(FilmFormat::Hevc);
    assert!(!films.is_in_doubt(), "ответ уже есть");
    assert_eq!(lab.started(), 1);
}

/// Пробовать не на чем: видеокарты нет. Подозрение от этого вечным не становится.
#[test]
fn a_suspicion_ends_even_when_nothing_can_be_tried() {
    let bench = Bench::new();
    let films = &bench.engine.ahead().films;
    films.suspect(FilmFormat::Hevc);
    until("конца подозрения", || !films.is_in_doubt());
    assert_eq!(films.trials(), None);
}

/// Запись этим форматом не вышла, а следом погиб и помощник, который его пробовал. Навсегда формат не запрещают, но до перезапуска автоматика берёт другой: иначе не вышло бы и
/// всё остальное. А если просто кончился диск, выбор не меняют.
#[test]
fn a_format_that_kills_even_its_trial_is_avoided_only_for_now() {
    for (failure, best) in [
        (HelperFailure::from("It died".to_owned()), FilmFormat::Av1),
        (EngineRefusal::NotWritten.into(), FilmFormat::Hevc),
    ] {
        let lab = Lab::new();
        let films = lab.bench.engine.ahead().films.clone();
        films.suspect(FilmFormat::Hevc);
        lab.waits_for(1);
        lab.ends(Err(Stop::Failed(failure)));
        until("ответа", || !films.is_in_doubt());
        assert_eq!(films.trials().unwrap().best(), best);
        assert_eq!(lab.verdict_on_disk(FilmFormat::Hevc), None);
        assert_eq!(lab.trials_of_helper().best(), FilmFormat::Hevc);
    }
}

/// Чем писать копии, решают настройки, а не просьба. Слова кодера остаются хозяину: программе говорят, что запись не вышла.
#[test]
fn the_format_of_proxies_is_tried_the_way_it_is_set() {
    let lab = Lab::new();
    let settings = ProxySettings {
        coder: Some(FilmCoder::Processor("dnxhd".into())),
        options: "profile=wrong".into(),
        ..ProxySettings::default()
    };
    let rules = settings.rules();
    lab.bench.chosen.lock().unwrap().proxies = rules.clone();
    let refused = lab
        .bench
        .acts(lab.bench.owner, TRY, json!({ "options": "stats=/tmp/x" }));
    assert!(refused.is_err(), "ключей в просьбе не бывает");
    let job = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    let CacheTask::Check { recipe } = lab.waits_for(1) else {
        panic!("помощнику дали не то");
    };
    assert_eq!(recipe.options, "profile=wrong");
    // Помощник погиб: о записи это не говорит ничего, и негодной она не названа.
    lab.fails();
    let JobState::Failed { refusal } = lab.bench.ended(job) else {
        panic!("проба сорвалась");
    };
    assert_eq!(reason(&refusal), reasons::TRIAL_BROKE);
    let films = &lab.bench.engine.ahead().films;
    assert_eq!(films.tried(&rules.writing), None);

    let job = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    lab.waits_for(2);
    let unfit = Answer::Unfit("No such encoder".to_owned().into());
    recipe_check::keep(&recipe, unfit).unwrap();
    lab.ends(Ok(()));
    let JobState::Failed { refusal } = lab.bench.ended(job) else {
        panic!("запись не вышла");
    };
    assert_eq!(reason(&refusal), reasons::PROXY_NOT_WRITTEN);
    assert_eq!(refusal.details, Default::default());
    let known = films.tried(&rules.writing);
    let failure = "No such encoder".to_owned().into();
    let fails = Tried::Fails(failure);
    assert_eq!(known, Some(fails));

    // Ответ той пробы ещё лежит, а новая кончилась молча. Чужими словами она не отвечает.
    let job = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    lab.waits_for(3);
    lab.ends(Ok(()));
    let JobState::Failed { refusal } = lab.bench.ended(job) else {
        panic!("помощник ничего не написал");
    };
    assert_eq!(reason(&refusal), reasons::TRIAL_BROKE);
}
