//! Пробы форматов и своей записи: одна рука, один кодер на всю программу, и показ с экспортом впереди них.
use super::{
    cache_lab::{Lab, until},
    card::still,
    *,
};
use crate::{
    cache_making::CacheTask,
    engine::format_trials::Verdict,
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
    lab.fails();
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
    lab.fails();
    until("ответа", || !films.is_in_doubt());
    assert_eq!(films.trials().unwrap().best(), FilmFormat::Av1);
    films.suspect(FilmFormat::Hevc);
    assert!(!films.is_in_doubt(), "ответ уже есть");
    assert_eq!(lab.started(), 1);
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
    lab.fails();
    let JobState::Failed { refusal } = lab.bench.ended(job) else {
        panic!("запись не вышла");
    };
    assert_eq!(reason(&refusal), reasons::PROXY_NOT_WRITTEN);
    assert_eq!(refusal.details, Default::default());
    let known = lab.bench.engine.ahead().films.tried(&rules.writing);
    let failure = "No such encoder".to_owned().into();
    let fails = Tried::Fails(failure);
    assert_eq!(known, Some(fails));
}
