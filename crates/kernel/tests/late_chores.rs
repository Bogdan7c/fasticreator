//! Общие дела правки доделывают уже после неё, и за это время может случиться всё. Дело прежнего проекта новому не вредит, даже
//! если на нём упал расчёт.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    cut::desk_with_cuts,
    desk::{Client, clips, fade, film, opened, package, settings},
    falling::{Crashes, Falling},
};
use protocol::*;
use std::sync::{Arc, OnceLock};

/// Правка чужого клиента вышла, и за ней убирают: отменённый шаг истории больше не нужен. Посреди уборки человек открыл другой
/// проект и сделал в нём первую правку. Отменить её он может, на каком бы шаге его ни застали.
#[test]
fn a_late_chore_does_not_take_the_undo_of_the_next_project() {
    let mut cuts = 0;
    for entry in 1..20 {
        let (desk, cut) = desk_with_cuts(film(), settings(), |own| own);
        let ann = desk.editor("ann");
        let clips = clips(&desk.document());
        let made = ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
        let undone = ann.undo("undo", made.revision).unwrap();
        let two = package("two", undone.revision, vec![fade(&clips[0], 50.0)]);
        let (host, owner, clip) = (desk.host.clone(), desk.owner(), clips[1].clone());
        cut.before_entry(entry, move || {
            host.open(opened(film())).unwrap();
            owner.send("human", vec![fade(&clip, 33.0)]).unwrap();
        });
        let _ = ann.edit(two);
        if !cut.has_happened() {
            break;
        }
        cuts += 1;
        assert!(!desk.host.is_damaged(), "вход {entry}");
        let view = desk.session.view(desk.window).unwrap();
        assert!(view.can_undo, "вход {entry}: отмена человека пропала");
        assert!(desk.session.undo(desk.window).unwrap().is_restored());
        assert_eq!(desk.document(), film(), "вход {entry}");
    }
    assert!(cuts > 4, "сосед успел всего {cuts} раз");
}

/// Чужой жест перекладывали на новую версию, расчёт под ним упал, а проект к этому времени уже другой, и в нём у того же клиента
/// другой жест. Он цел, и проект тоже.
#[test]
fn a_crash_of_a_late_chore_is_not_about_the_next_project() {
    let mut cuts = 0;
    for entry in 1..20 {
        let scene = Falling::new();
        let (desk, cut) = desk_with_cuts(scene.project.clone(), settings(), |own| own);
        let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
        let view = desk.session.view(desk.window).unwrap();
        let ready = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
        desk.host.learn(&view.learned(ready.clone()));
        ann.begin(1).unwrap();
        ann.show(1, 1, vec![scene.hold_on()]).unwrap();
        let crashes = Crashes::known(&ready, &view.confirmed);
        desk.host.learn(&view.learned(crashes));
        let next: Arc<OnceLock<Client>> = Arc::default();
        let (host, slot, hand) = (desk.host.clone(), next.clone(), ann.clone());
        // Не тот, который правит сосед: иначе проба под рукой и правда была бы другой.
        let clip = clips(&film())[1].clone();
        assert_ne!(clip, scene.boxed);
        let of_ann = clip.clone();
        cut.before_entry(entry, move || {
            host.open(opened(film())).unwrap();
            hand.begin(2).unwrap();
            hand.show(2, 1, vec![fade(&of_ann, 33.0)]).unwrap();
            assert!(slot.set(hand).is_ok());
        });
        let _ = bob.send("fade", vec![fade(&scene.boxed, 40.0)]);
        if !cut.has_happened() {
            break;
        }
        cuts += 1;
        assert!(!desk.host.is_damaged(), "вход {entry}");
        let hand = next.get().unwrap();
        let open = hand.situation().gesture.map(|open| open.gesture);
        assert_eq!(open, Some(GestureId(2)), "вход {entry}");
        hand.commit(2, 1, "next").unwrap();
        assert_eq!(hand.opacity(&clip), 33.0);
    }
    assert!(cuts > 3, "сосед успел всего {cuts} раз");
}
