//! Общую полку кеша пополняют и помощник служб, и экспорт: недостающее он делает сам. Рисуют по ней и окно, и файл, и знать о готовом они обязаны одинаково: иначе человек видит одно, а в файле другое.
use super::{
    cache_lab::{Lab, until},
    edges::task,
    *,
};
use crate::{
    cache_making::{CacheTask, Shelved},
    engine::{ahead::footage::FootageJob, shelves::Shelves},
    export::RunEvent,
    model::steadiness::Steadiness,
    session::services::ahead::{postponed::WAITING, prepare::PREPARE},
};
use media_engine::{denoise::CleanPart, films::FilmFormat, steady::EdgePart, time::MediaTime};

impl Lab {
    /// Человек готовить впрок не просил: службы ждут, а экспорт всё делает сам.
    fn is_left_to_exports(&self) {
        let mut chosen = self.bench.chosen.lock().unwrap();
        chosen.ahead.in_background = false;
    }

    /// Помощник экспорта дописал это и сказал о нём, а потом кончил и само видео.
    fn exports_with(&self, filled: Vec<Shelved>) {
        self.orders_a_video();
        // За один шаг очередь только заводит помощника, а слышит его со следующего.
        self.desk.advance();
        for own in filled {
            self.exports.send(RunEvent::Shelved(Box::new(own)));
        }
        self.exports.send(RunEvent::Finished);
        self.desk.advance();
        self.attention.stir();
    }

    /// Другой процесс положил на ту же полку чистый кусок: здешняя память о полке про него не знает.
    fn another_process_cleans(&self, part: &CleanPart) {
        let shelves = Shelves::within(self.folder.path().join("shelves"));
        shelves.clean.keep_unmade(part).unwrap();
    }

    /// Просит показать этот отрезок таким, каким его отдаст экспорт.
    fn checks_by_originals(&self, from: &str, to: &str) -> JobId {
        let range = json!({ "start": from, "end": to });
        let input = json!({ "frames": { "range": range, "purpose": "originals" } });
        self.bench.orders(self.bench.owner, PREPARE, input)
    }

    /// Чего не хватает клипу, который просит убрать шум.
    fn noisy_part(&self) -> CleanPart {
        let job = || {
            let plan = self.known().footage.settled()?;
            plan.in_order(MediaTime::ZERO).into_iter().next()
        };
        until("плана улучшений", || job().is_some());
        match job() {
            Some(FootageJob::Clean(part)) => part,
            other => panic!("ждали чистки: {other:?}"),
        }
    }
}

/// Края достроил экспорт. Путь камеры считают заново: иначе в окне картинка осталась бы крупнее, чем в файле.
#[test]
fn edges_made_by_an_export_reach_the_preview() {
    let (lab, parts) = Lab::shaking();
    lab.is_left_to_exports();
    let asked = lab.steady.state().asked.len();
    lab.steady.state().lacking.clear();
    lab.exports_with(parts.iter().cloned().map(Shelved::Edges).collect());
    until("нового пути", || {
        lab.steady.state().asked.len() > asked && lab.lacking().is_empty()
    });
    lab.stays_with(0);
}

/// И чистый файл от экспорта окно показывает сразу, а не когда снова заглянет на полку.
#[test]
fn a_file_improved_by_an_export_is_shown_at_once() {
    let lab = Lab::with_three_clips();
    lab.is_left_to_exports();
    lab.shows();
    let part = lab.noisy_part();
    assert!(!lab.shelves.clean.has(&part));
    lab.another_process_cleans(&part);
    lab.exports_with(vec![Shelved::Clean(part.clone())]);
    assert!(lab.shelves.clean.has(&part));
    until("плана без чистки", || {
        let plan = lab.known().footage.settled();
        plan.is_some_and(|plan| !plan.has_work())
    });
}

/// Предмет вырезал экспорт. Плёнка уже на полке, и картинку в окне собирают заново: человек видел клип без маски.
#[test]
fn objects_cut_out_by_an_export_redraw_the_picture() {
    let lab = Lab::with_three_clips();
    let masks = lab.bench.engine.objects().masks();
    let before = masks.grown();
    lab.exports_with(vec![Shelved::Objects]);
    let now = masks.grown();
    assert!(
        now[0] > before[0] && now[1] > before[1],
        "{before:?} {now:?}"
    );
}

/// Кеш полон, а проверке по исходникам не хватает одних краёв. Делают их и при полном кеше, поэтому просьба не откладывается. Край не дался — кадры рисуют и без него, как рисует их экспорт.
#[test]
fn a_full_cache_does_not_keep_a_range_from_its_edges() {
    let lab = Lab::with_three_clips();
    let clip = lab.bench.document().tracks()[0].clips()[0].id();
    lab.bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    });
    lab.fills_cache(true);
    let job = lab.checks_by_originals("0s", "1s");
    let edges = EdgePart {
        source: lab.folder.path().join("street.mp4"),
        profile: None,
        number: 0,
    };
    assert_eq!(lab.waits_for(1), task(&edges, FilmFormat::Hevc));
    lab.ends(Ok(()));
    assert!(matches!(lab.waits_for(2), CacheTask::Frames(_)));
    lab.ends(Ok(()));
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("просьба не кончилась");
    };
    assert_eq!(result.unwrap().get("waits_for"), None);
}

/// Просьба ждёт места под чистый файл, а сделал его экспорт. Место больше ни к чему, и ждать его нечего.
#[test]
fn a_request_put_off_for_room_notices_that_its_file_has_come() {
    let lab = Lab::with_three_clips();
    lab.is_left_to_exports();
    lab.shows();
    let part = lab.noisy_part();
    lab.fills_cache(true);
    let job = lab.checks_by_originals("8s", "9s");
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("просьба держит руку помощника");
    };
    assert_eq!(result.unwrap()["waits_for"], json!("room"));
    lab.attention.stir();
    lab.stays_with(0);

    lab.another_process_cleans(&part);
    lab.exports_with(vec![Shelved::Clean(part)]);
    assert!(matches!(lab.waits_for(1), CacheTask::Frames(_)));
    lab.ends(Ok(()));
    until("просьба исполнена", || {
        lab.reads(WAITING).is_empty()
    });
}
