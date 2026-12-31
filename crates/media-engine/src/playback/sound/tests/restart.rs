//! Остановили, поправили монтаж и пустили снова. Сведение в проигрывателе прежнее, а в динамиках
//! от старого монтажа не остаётся ничего.
use super::*;
use crate::test_support::{CANVAS, range};

/// Место пуска: головка стоит на нём оба раза.
const FROM: f64 = 1.0;

/// Клип удалили, обрезали по головке или сдвинули вправо. От головки и дальше монтаж молчит.
#[test]
fn an_edit_on_pause_leaves_no_trace_of_the_old_sound() {
    let mut deleted = level_montage();
    deleted.audio_clips.clear();
    let mut trimmed = level_montage();
    trimmed.audio_clips[0].range = range(0.0, FROM);
    let mut moved = level_montage();
    moved.audio_clips[0].range = range(5.0, 6.0);
    for (name, edited) in [
        ("удалён", deleted),
        ("обрезан", trimmed),
        ("сдвинут", moved),
    ] {
        let card = StandCard::default();
        let player = player_on(&card, level_montage());
        player.seek(seconds(FROM));
        player.play(1.0);
        wait_for(|| player.card_report().run.filter(|run| run.frames > 5_000));
        player.pause();
        wait_for(|| card.played().ends_with(&[0.0; 512]).then_some(()));
        let first = player.card_report().run.unwrap();
        // Сведение ушло вперёд карты не дальше, чем на её запас и на взгляд лимитера.
        let ahead = (STOCK.as_secs_f64() * f64::from(RATE)) as u64 + 2 * BLOCK_FRAMES as u64;
        let heard_before = card.played().len();

        player.set_content(Arc::new(edited), CANVAS);
        // Пауза встаёт на границу кадра, а человек возвращает головку на прежнее место.
        player.seek(seconds(FROM));
        player.play(1.0);
        wait_for(|| {
            let run = player.card_report().run?;
            let has_passed_the_edit = run.frames > first.frames + ahead;
            (run.start > first.start && has_passed_the_edit).then_some(())
        });
        let heard = card.played().split_off(heard_before);
        let loudest = heard.iter().fold(0.0f32, |top, one| top.max(one.abs()));
        assert_eq!(loudest, 0.0, "{name}: слышно то, чего в монтаже нет");
    }
}
