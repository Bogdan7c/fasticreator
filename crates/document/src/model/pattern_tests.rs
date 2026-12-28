use super::*;

const LEAD: InstrumentId = InstrumentId::from_value(1);

fn beat(quarter: i64) -> Anchor {
    Anchor::Beat(Beat::new(quarter, 0, 1))
}

fn note(from: i64) -> Note {
    Note::new(beat(from), beat(from + 1), 60.0)
}

fn pattern(notes: &[(u64, i64)]) -> Pattern {
    let mut pattern = Pattern::new("P".to_owned(), beat(4), LEAD);
    for (id, from) in notes {
        pattern.put(LEAD, NoteId::from_value(*id), note(*from));
    }
    pattern
}

/// Двое правят разные ноты одного паттерна: остаются обе правки, порядок рук не важен.
#[test]
fn different_notes_are_merged() {
    let then = pattern(&[(10, 0), (11, 1), (12, 2)]);
    let mut ours = then.clone();
    ours.change(NoteId::from_value(10), |note| note.pitch = 72.0);
    ours.put(LEAD, NoteId::from_value(20), note(3));
    let mut theirs = then.clone();
    assert!(theirs.remove(NoteId::from_value(12)));
    theirs.change(NoteId::from_value(11), |note| note.strength = 0.5);
    let merged = ours.inherited(&then, &theirs, Way::Edits);
    assert_eq!(merged, theirs.inherited(&then, &ours, Way::Edits));
    let ids: Vec<_> = merged.notes().map(|(_, id, _)| id.value()).collect();
    assert_eq!(ids, [10, 11, 20]);
    let [first, second] = [10, 11].map(|id| merged.note(NoteId::from_value(id)).unwrap().1);
    assert_eq!((first.pitch, second.strength), (72.0, 0.5));
}

/// Партия второго инструмента появляется со своей первой нотой: завели её двое сразу — ноты обоих на месте.
#[test]
fn a_new_part_is_started_by_two_at_once() {
    const BASS: InstrumentId = InstrumentId::from_value(2);
    let then = pattern(&[(10, 0)]);
    let [mut ours, mut theirs] = [then.clone(), then.clone()];
    ours.put(BASS, NoteId::from_value(20), note(1));
    theirs.put(BASS, NoteId::from_value(21), note(2));
    let merged = ours.inherited(&then, &theirs, Way::Edits);
    assert_eq!(merged, theirs.inherited(&then, &ours, Way::Edits));
    let bass: Vec<_> = merged.part(BASS).unwrap().iter().collect();
    assert_eq!(bass.len(), 2);
    // Один отменил свою ноту вместе с партией, вторая нота партию держит.
    let left = merged.inherited(&ours, &then, Way::Edits);
    let bass: Vec<_> = left.part(BASS).unwrap().iter().map(|(id, _)| id).collect();
    assert_eq!(bass, [NoteId::from_value(21)]);
    // Без нот партия уходит туда же, откуда пришла.
    assert_eq!(ours.inherited(&ours, &then, Way::Edits), then);
}

#[test]
fn a_note_must_be_playable() {
    let good = note(1);
    assert!(good.is_playable());
    let backwards = Note::new(beat(2), beat(1), 60.0);
    let early = Note::new(beat(-1), beat(1), 60.0);
    let odd = Note {
        pitch: f32::NAN,
        ..good.clone()
    };
    for broken in [backwards, early, odd] {
        assert!(!broken.is_playable(), "{broken:?}");
    }
    // Какая опора позже, без темпа не узнать.
    let second = Anchor::Time(ProjectTime::from_ticks(1));
    assert!(Note::new(beat(8), second, 60.0).is_playable());
    let mut short = pattern(&[]);
    assert!(!short.set_length(Anchor::Beat(Beat::ZERO)));
    assert_eq!(short.length, beat(4));
}

#[test]
fn a_copy_shares_no_numbers_with_its_original() {
    let original = pattern(&[(10, 0), (11, 1)]);
    let mut next = 100;
    let copy = original.copied(
        |_| InstrumentId::from_value(2),
        |_| {
            next += 1;
            NoteId::from_value(next)
        },
    );
    assert!(copy.part(LEAD).is_none());
    let part = copy.part(InstrumentId::from_value(2)).unwrap();
    let notes: Vec<_> = part
        .iter()
        .map(|(id, note)| (id.value(), note.from))
        .collect();
    assert_eq!(notes, [(101, beat(0)), (102, beat(1))]);
}
