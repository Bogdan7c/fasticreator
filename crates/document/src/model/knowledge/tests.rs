#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::{
    ids::ClipId,
    mask::MaskVector,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    steadiness::{
        Steadiness, SteadyOrder, SteadyPath, SteadyPicture, SteadyPictures, SteadyQuestion,
    },
    test_support_bodies::TellsRide,
    time::{Time, TimeSpan},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Путь камеры, который ничего не двигает.
#[derive(Debug)]
struct Still;

impl essence::Essence for Still {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.word("Still");
    }
}

impl SteadyPath for Still {
    fn place(&self, _: Time, point: MaskVector) -> MaskVector {
        point
    }

    fn origin(&self, _: Time, point: MaskVector) -> MaskVector {
        point
    }

    fn turn(&self, _: Time) -> (f32, f32) {
        (1.0, 0.0)
    }
}

/// Проект с одним файлом и вопрос о пути его камеры.
fn filmed() -> (Project, SteadyQuestion) {
    let mut project = Project::new(Default::default());
    let video = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("shaky.mp4", video, seconds(8.0));
    let source = project.add_source(source).unwrap();
    let order = SteadyOrder {
        source,
        steadiness: Steadiness::default(),
        span: TimeSpan::new(Time::ZERO, seconds(8.0)),
    };
    let question = project.steady_question(order).unwrap();
    (project, question)
}

/// Набор неизменяем: у того, кто держит прежний, ответы прежние, а версия растёт только от нового ответа.
#[test]
fn a_new_answer_makes_a_new_version_and_leaves_the_old_one_alone() {
    let (project, question) = filmed();
    let nothing = Knowledge::default();
    let picture = SteadyPicture::new(Arc::new(Still));
    let ready: SteadyPictures = [(question.clone(), Told::Exact(Some(picture)))]
        .into_iter()
        .collect();
    let steadied = nothing.with_steady_pictures(ready.clone());
    assert!(steadied.revision() > nothing.revision());
    assert_eq!(nothing.steady_pictures().told(&question), Told::NotReady);
    assert!(matches!(
        steadied.steady_pictures().told(&question),
        Told::Exact(Some(_))
    ));
    // Тот же ответ второй раз ничего не меняет.
    let again = steadied.with_steady_pictures(ready);
    assert_eq!(again.revision(), steadied.revision());

    let file = question.file;
    let heard = steadied.with_heard(steadied.heard().with(file, None));
    assert!(heard.revision() > steadied.revision());
    assert!(heard.heard().knows(file) && !steadied.heard().knows(file));

    let fallen = heard.with_bodies(&project, Some(Arc::new(TellsRide(Told::NotReady))));
    assert!(fallen.revision() > heard.revision());
    assert!(fallen.bodies_of(&project).is_some() && heard.bodies_of(&project).is_none());
    assert!(fallen.without_bodies().bodies_of(&project).is_none());

    let next = fallen.for_another_project();
    assert!(next.revision() > fallen.revision());
    assert!(next.bodies_of(&project).is_none() && !next.heard().knows(file));
}

/// Та же просьба о другом содержимом файла — другой вопрос: прежний путь к нему не относится.
#[test]
fn an_answer_belongs_to_its_own_file() {
    let (mut project, question) = filmed();
    let picture = SteadyPicture::new(Arc::new(Still));
    let ready = [(question.clone(), Told::Exact(Some(picture)))];
    let pictures: SteadyPictures = ready.into_iter().collect();
    let source = question.order.source;
    project
        .relink_media_source(source, "/media/another.mp4")
        .unwrap();
    let relinked = project.steady_question(question.order).unwrap();
    assert_ne!(question.file, relinked.file, "у другого файла своя метка");
    assert_eq!(pictures.told(&relinked), Told::NotReady);
}

/// Показу годится прошлый ответ, подтверждению — нет, и вопрос запоминают, только когда ответ понадобился.
#[test]
fn a_rough_answer_is_only_for_looking() {
    let document = Project::new(Default::default());
    let question = || Question::Fall {
        clip: ClipId::from_value(7),
        at: seconds(1.0),
    };
    let looking = Knowledge::default();
    assert_eq!(looking.admit(Told::Rough(5), question).get(), Some(&5));
    assert_eq!(looking.unanswered(), []);

    let strict = looking.for_command(&document);
    let unused = strict.admit(Told::Rough(5), question);
    assert_eq!(unused.peek(), None);
    assert_eq!(strict.unanswered(), [], "ответом ещё не воспользовались");
    assert_eq!(unused.get(), None);
    assert_eq!(unused.get(), None);
    assert_eq!(strict.unanswered(), [question()], "один вопрос — один раз");

    let strict = looking.for_command(&document);
    assert_eq!(strict.admit(Told::Exact(Some(5)), question).take(), Some(5));
    assert_eq!(strict.admit(Told::<u8>::Exact(None), question).take(), None);
    assert_eq!(strict.unanswered(), []);
    assert_eq!(strict.admit(Told::<u8>::NotReady, question).take(), None);
    assert_eq!(strict.unanswered(), [question()]);
}

/// Ответу больше не верят: показывать его можно, а последним словом он уже не служит. Не вышло — и показывать нечего, пока не посчитают снова.
#[test]
fn a_doubted_answer_is_shown_but_is_not_the_last_word() {
    let (_, question) = filmed();
    let picture = SteadyPicture::new(Arc::new(Still));
    let known = SteadyPictures::default();
    let exact = known.with(question.clone(), Told::Exact(Some(picture.clone())));
    assert_eq!(exact.settled(&question), Some(Some(&picture)));
    let doubted = exact.with(question.clone(), Told::Rough(picture.clone()));
    assert_eq!(doubted.settled(&question), None);
    assert_eq!(doubted.told(&question), Told::Rough(picture));
    let every = std::slice::from_ref(&question);
    assert_eq!(doubted.only_for(every), doubted, "показывать ещё есть кому");

    let failed = known.with(question.clone(), Told::Exact(None));
    assert_eq!(failed.settled(&question), Some(None));
    let doubted = failed.with(question.clone(), Told::NotReady);
    assert_eq!(doubted.settled(&question), None);
    assert_eq!(doubted.told(&question), Told::NotReady);
}

/// Две службы взяли один снимок и ответили по очереди. В наборе оба ответа, версия у него новая, а порядок ответов ничего не
/// меняет.
#[test]
fn answers_of_two_services_are_joined() {
    let (project, question) = filmed();
    let seen = Knowledge::default();
    let picture = SteadyPicture::new(Arc::new(Still));
    let steady = [(question.clone(), Told::Exact(Some(picture)))];
    let steadied = seen.with_steady_pictures(steady.into_iter().collect());
    let heard = seen.with_heard(seen.heard().with(question.file, None));
    let bodies: Arc<dyn Bodies> = Arc::new(TellsRide(Told::NotReady));
    let fallen = seen.with_bodies(&project, Some(bodies));
    let services = [&steadied, &heard, &fallen];
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let mut now = seen.clone();
        for service in order {
            let next = now.joined_by(&seen, services[service]);
            assert!(next.revision() > now.revision());
            now = next;
        }
        assert!(matches!(
            now.steady_pictures().told(&question),
            Told::Exact(Some(_))
        ));
        assert!(now.heard().knows(question.file), "{order:?}");
        assert!(now.bodies_of(&project).is_some(), "{order:?}");
    }
}

/// Служба держит давний снимок и шлёт от него уточнения. Последнее стоит вместо прежнего, а номера у наборов разные, хотя сама
/// она оба считала следующими за одним.
#[test]
fn a_later_answer_from_an_old_snapshot_takes_its_place() {
    let (project, _) = filmed();
    let seen = Knowledge::default();
    let answer = || {
        let bodies: Arc<dyn Bodies> = Arc::new(TellsRide(Told::NotReady));
        (seen.with_bodies(&project, Some(bodies.clone())), bodies)
    };
    let ((first, _), (second, bodies)) = (answer(), answer());
    assert_eq!(first.revision(), second.revision());
    let now = seen.joined_by(&seen, &first);
    let next = now.joined_by(&seen, &second);
    assert!(next.revision() > now.revision());
    assert!(Arc::ptr_eq(next.bodies_of(&project).unwrap(), &bodies));
}

/// Служба не сказала ничего нового — набор тот же самый, и никого переспрашивать не надо. Убрала свой прежний ответ — его больше
/// нет, а на то, что тем временем ответили заново, её «убрать» не относится.
#[test]
fn a_service_removes_only_what_it_has_seen() {
    let (project, question) = filmed();
    let body = || -> Arc<dyn Bodies> { Arc::new(TellsRide(Told::NotReady)) };
    let seen = Knowledge::default().with_bodies(&project, Some(body()));
    let heard = seen.with_heard(seen.heard().with(question.file, None));
    let now = seen.joined_by(&seen, &heard);
    let same = now.joined_by(&seen, &seen);
    assert_eq!(same.revision(), now.revision());
    assert!(same.heard() == now.heard());

    let dropped = seen.watching_only(&[]);
    let without = now.joined_by(&seen, &dropped);
    assert!(without.revision() > now.revision());
    assert!(without.bodies_of(&project).is_none());
    assert!(without.heard().knows(question.file));

    let fresh = body();
    let answered = now.with_bodies(&project, Some(fresh.clone()));
    let kept = answered.joined_by(&seen, &dropped);
    assert!(Arc::ptr_eq(kept.bodies_of(&project).unwrap(), &fresh));
}
