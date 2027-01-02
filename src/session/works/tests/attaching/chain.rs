//! У двух работ одного броска отсчёт один: что было в миг, когда клип отпустили. Вторая своего не заводит, сколько бы между ними ни прошло.
use super::*;
use crate::{
    model::{
        ids::MaskId,
        project::{MaskEdit, TrackingEdit},
        tracking::Follow,
    },
    session::services::objects::search::REPEATS,
};
use operations::wire::ids::Numbered as _;
use protocol::Action;

const PURSUIT: Pursuit = Pursuit {
    variant: VariantId::MAIN,
    former: Former::NamedIn(REPEATS),
};

impl Street {
    /// За одним предметом уже следят, и за ним едет старый титр. Ответ — его привязка.
    fn has_led_title(&self) -> Follow {
        let job = self.searches(self.leading_title());
        self.finds(240, Some(Ok(())));
        told(self.bench.ended(job));
        self.tie_of(self.title).unwrap()
    }

    fn tie_of(&self, clip: ClipId) -> Option<Follow> {
        let document = self.bench.document();
        document.clip(clip).unwrap().follow().copied()
    }

    /// Рука привязывает клип к уже известному предмету.
    fn ties(&self, clip: ClipId, follow: Follow) {
        let edit = TrackingEdit::Follow {
            clip,
            follow: Some(follow),
            seen_at: Time::ZERO,
        };
        self.bench.person(EditorCommand::EditTracking(edit));
    }

    /// Бросает обеими просьбами сразу, как окно: вторую составляют по итогу первой.
    fn pursues(&self, customer: &Customer<'_>, input: Value) -> (Ticket, Ticket) {
        let attach = customer.action(ATTACH, "attach", input);
        let work = customer.clerk.pursue(attach, PURSUIT);
        let search = customer.action(SEARCH, "search", Value::Null);
        let next = move |told: &Value| {
            let input = search_of(told);
            Some(Action { input, ..search })
        };
        let path = (customer.clerk).pursue_with_result_of(&work, next, PURSUIT);
        (work, path)
    }

    /// Конец просьбы, а поиск, если до него дойдёт, находит предмет.
    fn finds_if_sought(&self, customer: &Customer<'_>, ticket: &Ticket) -> JobState {
        until("конца", || {
            if !self.orders().is_empty() {
                self.finds(240, Some(Ok(())));
            }
            customer.state(ticket).is_over()
        });
        customer.state(ticket)
    }
}

/// Титр бросили на лицо, а пока на кадр ещё смотрели, его рукой привязали к другому предмету. Привязали позже броска: титр остаётся при своей привязке и там, где его отпустили, а лишнего
/// предмета в проекте нет.
#[test]
fn a_title_tied_while_its_picture_is_looked_at_keeps_its_tie() {
    let sight = sight();
    let street = Street::seeing(&sight);
    let by_hand = street.has_led_title();
    let (title, input) = street.drops(ON_FACE);
    let dropped_at = street.place_of(title);
    sight.faces.state().is_slow = true;
    let customer = Customer::of(&street.bench);
    let (_, path) = street.pursues(&customer, input);
    until("взгляда", || sight.looks() == 1);
    street.ties(title, by_hand);
    sight.faces.state().is_slow = false;
    let end = street.finds_if_sought(&customer, &path);
    assert!(matches!(end, JobState::Failed { .. }), "{end:?}");
    assert_eq!(street.tie_of(title), Some(by_hand));
    assert_eq!(street.place_of(title), dropped_at);
    assert_eq!(street.objects().len(), 1);
}

/// То же между двумя работами: клип уже встал у лица, а о пути ещё не просили. Отказ говорит, что именно решили позже. Так же и с маской, которую завела первая работа. Просят без оговорок — это
/// новая просьба, и она вправе привязать заново.
#[test]
fn what_is_tied_between_the_two_works_keeps_its_tie() {
    for is_mask in [false, true] {
        let street = Street::seeing(&sight());
        let by_hand = street.has_led_title();
        let (told, title) = if is_mask {
            (blurs_the_face(&street), None)
        } else {
            let (title, input) = street.drops(ON_FACE);
            (street.attaches(input), Some(title))
        };
        match title {
            Some(title) => street.ties(title, by_hand),
            None => {
                let name = told["mask"].as_str().unwrap().parse().unwrap();
                let edit = MaskEdit::Follow {
                    mask: MaskId::of_name(&name).unwrap(),
                    follow: Some(by_hand),
                    seen_at: Time::ZERO,
                };
                let clip = street.clip;
                street
                    .bench
                    .person(EditorCommand::EditClipMask { clip, edit });
            }
        }
        let before = street.bench.document();
        let mut search = search_of(&told);
        let refused = (street.bench).acts(street.bench.owner, SEARCH, search.clone());
        let refused = refused.expect_err("привязали бы заново");
        assert_eq!(reason(&refused), "job.target_changed", "{is_mask}");
        assert_eq!(refused.details["changed"], json!(["follow"]));
        assert!(street.bench.document() == before);

        search.as_object_mut().unwrap().remove(REPEATS);
        let job = street.searches(search);
        street.finds(240, Some(Ok(())));
        assert_eq!(
            super::super::objects::told(street.bench.ended(job))["attached"],
            true
        );
        assert_eq!(street.objects().len(), 2, "{is_mask}");
    }
}

/// Повтор или вторая просьба броска ждут, пока их составят, а через ту же память проходит сколько угодно чужих просьб. О своей первой они помнят: предмет находят.
#[test]
fn what_still_waits_keeps_its_first_request() {
    for is_repeat in [true, false] {
        let sight = sight();
        let street = Street::seeing(&sight);
        let folder = TempDir::new("street-waits");
        street.holds_film(&folder, 1);
        let customer = Customer::of(&street.bench);
        let (title, input) = street.drops(ON_FACE);
        let path = if is_repeat {
            let action = customer.action(SEARCH, "search", street.input());
            let path = customer.clerk.pursue(action, PURSUIT);
            until("поиска", || {
                !street.orders().is_empty() && path.is_placed()
            });
            customer.clerk.holds(true);
            // Тот же ролик переехал: ищут заново.
            let moved = folder.file("moved.mp4");
            puts_film(&moved, 1);
            street.bench.person(EditorCommand::RelinkMediaSource {
                media: street.video,
                path: moved.to_str().unwrap().to_owned(),
            });
            path
        } else {
            sight.faces.state().is_slow = true;
            let (_, path) = street.pursues(&customer, input);
            until("взгляда", || sight.looks() == 1);
            customer.clerk.holds(true);
            sight.faces.state().is_slow = false;
            path
        };
        until("второй просьбы", || {
            street.bench.quiet(ATTACH);
            street.orders().is_empty() && !path.is_placed()
        });
        for _ in 0..100 {
            street.attaches(street.attaching(ON_FACE));
        }
        customer.clerk.holds(false);
        let end = street.finds_if_sought(&customer, &path);
        assert!(matches!(end, JobState::Done { .. }), "{is_repeat}: {end:?}");
        assert_eq!(street.follows(title), !is_repeat);
    }
}

/// На кадр посмотрели, когда файл уже подменили, а проект этого ещё не заметил. Лицо видели в новом ролике, и путь найден в нём: так он и записан. Узнает проект о подмене — путь ему подходит.
#[test]
fn a_path_remembers_the_film_it_was_found_in() {
    let street = Street::seeing(&sight());
    let folder = TempDir::new("street-unknown");
    // Слежение за файлами увидело бы подмену само. Такой файл читают, пока не остановят, и проект о ней не узнаёт.
    let file = folder.file(&format!("{}.mp4", fake::ENDLESS));
    street.holds_film_in(&file, 1);
    puts_film(&file, 2);
    let (_, input) = street.drops(ON_FACE);
    let job = street.searches(search_of(&street.attaches(input)));
    street.finds(240, Some(Ok(())));
    told(street.bench.ended(job));
    let made_from = || {
        let document = street.bench.document();
        let object = document.tracked_objects().iter().next().unwrap();
        (object.made_from(), document.path_made_from(object))
    };
    let film = ContentMark::at(&file);
    assert_eq!(made_from().0, film);
    street.renews(film.unwrap());
    assert_eq!(made_from().1, MadeFrom::Current);
}
