use super::*;
use crate::model::text::text_edit;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Слова текста, каждое по секунде: первое с нулевой, второе с первой и так далее.
fn spoken(text: &str) -> WordTimes {
    let words = words_of(text).enumerate().map(|(place, text)| WordTime {
        text,
        start: seconds(place as f64),
        end: seconds(place as f64 + 1.0),
    });
    WordTimes::restore(words.collect(), text).unwrap()
}

/// Секунды, с которых звучат слова `after`, если им стал текст `before`.
fn edited(before: &str, after: &str) -> Vec<f64> {
    let mut words = spoken(before);
    let (removed, inserted) = text_edit(before, after);
    words.follow_edit(removed, inserted);
    assert!(
        WordTimes::restore(words.0.clone(), after).is_some(),
        "{words:?} не подходят к «{after}»"
    );
    let starts = words.starts(after, seconds(10.0));
    let round = |at: Time| (at.as_secs_f64() * 100.0).round() / 100.0;
    starts.into_iter().map(round).collect()
}

#[test]
fn a_corrected_word_keeps_its_time() {
    assert_eq!(edited("раз два три", "раз дво три"), [0.0, 1.0, 2.0]);
    assert_eq!(edited("раз два три", "раз двойка три"), [0.0, 1.0, 2.0]);
    assert_eq!(edited("раз два три", "раз, два три"), [0.0, 1.0, 2.0]);
    assert_eq!(edited("раз два три", "Раз два три"), [0.0, 1.0, 2.0]);
    assert_eq!(edited("раз два три", "раз\nдва три"), [0.0, 1.0, 2.0]);
}

#[test]
fn deleted_and_added_words_do_not_move_their_neighbours() {
    assert_eq!(edited("раз два три", "раз три"), [0.0, 2.0]);
    assert_eq!(edited("раз два три", "два три"), [1.0, 2.0]);
    let added = edited("раз два три", "раз два с половиной три");
    assert_eq!((added[0], added[1], added[4]), (0.0, 1.0, 2.0));
    assert!(added.is_sorted(), "{added:?}");
    // Слово в самом начале не отнимает время у первого.
    assert_eq!(edited("раз два", "ну раз два"), [0.0, 0.0, 1.0]);
}

#[test]
fn a_joined_and_a_divided_word_share_the_same_time() {
    assert_eq!(edited("раз два три", "раздва три"), [0.0, 2.0]);
    assert_eq!(
        edited("раз двадва три", "раз два два три"),
        [0.0, 1.0, 1.54, 2.0]
    );
    // Всё переписано: новые слова делят время прежних.
    assert_eq!(edited("раз два", "ёж ёж ёж ёж").first(), Some(&0.0));
    assert_eq!(edited("раз два", ""), [0.0; 0]);
}

#[test]
fn words_without_any_time_share_the_whole_clip_by_letters() {
    let starts = WordTimes::default().starts("а бвг", seconds(4.0));
    assert_eq!(starts, [seconds(0.0), seconds(1.0)]);
    assert!(WordTimes::default().starts("  ", seconds(4.0)).is_empty());
}

#[test]
fn a_moved_edge_moves_the_words_with_the_sound() {
    let mut words = spoken("раз два три");
    words.shift(seconds(-1.5));
    let starts = words.starts("раз два три", seconds(1.5));
    assert_eq!(starts, [-1.5, -0.5, 0.5].map(seconds));
}

#[test]
fn broken_times_are_refused() {
    let word = |text, start, end| WordTime {
        text,
        start: seconds(start),
        end: seconds(end),
    };
    assert!(WordTimes::restore(vec![word(0..1, 0.0, 1.0)], "Да").is_none());
    assert!(WordTimes::restore(vec![word(0..4, 0.0, 1.0)], "Да").is_some());
    assert!(WordTimes::restore(vec![word(0..4, 1.0, 0.0)], "Да").is_none());
    assert!(WordTimes::restore(vec![word(0..40, 0.0, 1.0)], "Да").is_none());
    let twice = vec![word(0..4, 0.0, 1.0), word(2..4, 1.0, 2.0)];
    assert!(WordTimes::restore(twice, "Да").is_none());
}
