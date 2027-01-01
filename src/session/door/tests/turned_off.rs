//! Отзыв из другой программы: как скоро отключённый коннектор теряет права.
use super::*;
use crate::disk_news::deaf::Deaf;

/// Редкий взгляд раньше этого не случится, а сам отзыв — дело миллисекунд или одной секунды.
const SOON: Duration = Duration::from_secs(5);

fn turn_off(folder: &TempDir, connector: &ConnectorId) {
    let mut list = connectors::Connectors::load(Some(&settings_in(folder)));
    list.edit(connector, |one| one.is_on = false).unwrap();
}

/// Ждёт, пока в открытой программе у коннектора не останется прав, и отвечает, долго ли ждал.
fn until_out(program: &Program, connector: &ConnectorId) -> Duration {
    let turned_off = Instant::now();
    wait("отзыв дошёл", || {
        program.rights_in_the_core(connector).is_empty()
    });
    turned_off.elapsed()
}

/// Дверь открывают, а в это самое время другая программа отключает коннектор. Попадёт отзыв до чтения списка, между чтением и подпиской на новости или после
/// них — он действует сразу, а не когда до списка дойдёт редкий взгляд.
#[test]
fn a_connector_turned_off_while_the_door_opens_is_out_at_once() {
    let folder = TempDir::new("door-opening");
    let elsewhere = Program::over(&folder);
    let (helper, _) = elsewhere.add("Helper", Level::Edit);
    for round in 0..40 {
        let back = DoorAction::LetIn(helper.clone());
        assert_eq!(elsewhere.desk.carry_out(back), Ok(DoorAnswer::Done));
        let mut opening = Program::over(&folder);
        assert!(!opening.rights_in_the_core(&helper).is_empty());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_micros(50 * round));
                turn_off(&folder, &helper);
            });
            opening.open(&folder);
        });
        let waited = until_out(&opening, &helper);
        assert!(waited < SOON, "круг {round}: отзыв ждал {waited:?}");
    }
}

/// Список лежит на сетевом диске, и отключили программу с другого компьютера. Подписку система принимает и там, а о чужой записи молчит.
#[test]
fn a_connector_turned_off_on_a_network_disk_is_out_soon() {
    let folder = TempDir::new("door-remote");
    let _remote = Deaf::remote(&settings_in(&folder));
    let elsewhere = Program::over(&folder);
    let (helper, _) = elsewhere.add("Helper", Level::Edit);
    let mut program = Program::over(&folder);
    program.open(&folder);
    assert!(!program.rights_in_the_core(&helper).is_empty());
    // Первый взгляд сторожа уже позади.
    std::thread::sleep(Duration::from_millis(300));
    turn_off(&folder, &helper);
    let waited = until_out(&program, &helper);
    assert!(waited < SOON, "отзыв ждал {waited:?}");
}

/// Новость о перемене потерялась, а ждать редкого взгляда нельзя: пока держат спешку, отзыв доходит за секунду.
#[test]
fn a_lost_news_costs_a_second_while_the_door_is_watched_closely() {
    let folder = TempDir::new("door-hurry");
    let elsewhere = Program::over(&folder);
    let (helper, _) = elsewhere.add("Helper", Level::Edit);
    let _lost = Deaf::lost(&settings_in(&folder));
    let mut program = Program::over(&folder);
    program.open(&folder);
    // Первый взгляд сторожа уже позади, следующий — через редкий срок.
    std::thread::sleep(Duration::from_millis(1500));
    let _hurry = program.desk.watch_closely();
    turn_off(&folder, &helper);
    let waited = until_out(&program, &helper);
    assert!(waited < Duration::from_secs(3), "отзыв ждал {waited:?}");
}
