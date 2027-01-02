//! Поломки, которые видит только собранный код: убранная команда, чтение, поле ответа или событие, неопубликованное событие и
//! правка, которая при той же схеме делает другое. Все вносятся в копию разом, а ловит каждую своя названная проверка.
//!
//! Сперва те же проверки гоняют на целой копии: красное после поломки доказывает что-то, только если до неё было зелёное.
//! Часть поломок видна только собранному приложению (его описанию, проверкам портов и служб): ему нужны Linux и FFmpeg, и там, где их нет, такие поломки
//! названы непроверенными.

use crate::{
    check::cargo_program,
    language,
    selftest::{Change, apply},
};
use anyhow::{Context, Result, bail};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
};

/// Чем поломку обязаны поймать.
enum Caught {
    /// `cargo xtask language`: описание `file` разошлось с программой, и из него пропало `name`.
    Language {
        file: &'static str,
        name: &'static str,
    },
    /// Названный тест обязан упасть. Ошибка сборки падением не считается.
    Test {
        package: &'static str,
        target: &'static [&'static str],
        name: &'static str,
    },
}

/// Что нужно собрать, чтобы поймать поломку.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    /// Только переносимые крейты.
    Portable,
    /// Приложение или движок: им нужны Linux и FFmpeg.
    App,
}

struct Mutant {
    title: &'static str,
    needs: Needs,
    /// Обычно место одно. Проверку, которую программа делает дважды, убирают в обоих, иначе поломки нет.
    changes: &'static [Change],
    caught: Caught,
}

const MUTANTS: &[Mutant] = &[
    Mutant {
        title: "из языка пропала команда, которая есть в окне",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/operations/src/commands/timeline.rs",
            "\"track.set_muted\"",
            "\"track.set_muted_gone\"",
        )],
        caught: Caught::Language {
            file: "docs/core/language.json",
            name: "\"track.set_muted\"",
        },
    },
    Mutant {
        title: "из ответа чтения пропало поле",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/protocol/src/variant.rs",
            "#[serde(default, skip_serializing_if = \"Option::is_none\")]\n    pub made_by",
            "#[serde(skip)]\n    pub made_by",
        )],
        caught: Caught::Language {
            file: "docs/core/protocol.json",
            name: "made_by",
        },
    },
    Mutant {
        title: "отмена не опубликовала событие",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/session/history.rs",
            "composed, Some(body), now);",
            "composed, Some(body).filter(|_| false), now);",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "history"],
            name: "an_undo_takes_back_only_its_own",
        },
    },
    Mutant {
        title: "замок дорожки делает обратное, а схема та же",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/document/src/model/project/editing.rs",
            "replace(&mut track.locked, locked)",
            "replace(&mut track.locked, !locked)",
        )],
        caught: Caught::Test {
            package: "document",
            target: &["--lib"],
            name: "editor::tests::locked_track_rejects_property_edits",
        },
    },
    Mutant {
        title: "действие начинают без объявленного права",
        needs: Needs::Portable,
        // Сперва смотрят, есть ли оно вообще, а потом берут на него разрешение: убраны обе проверки.
        changes: &[
            Change::Rename(
                "crates/kernel/src/session/actions.rs",
                "let rights = rights.unwrap_or_default().iter().copied();",
                "let rights = rights.unwrap_or_default().iter().copied().take(0);",
            ),
            Change::Rename(
                "crates/kernel/src/session/actions.rs",
                "let rights = capability.rights.iter();",
                "let rights = capability.rights.iter().take(0);",
            ),
        ],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "an_action_stops_at_its_right",
        },
    },
    Mutant {
        title: "право, названное входом, не спрашивают",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/session/actions.rs",
            ".chain(more))?;",
            ".chain(more.into_iter().take(0)))?;",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "a_right_named_by_the_input_is_demanded",
        },
    },
    Mutant {
        title: "чтение отдают без права",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/session/reads.rs",
            "for right in &reading.rights {",
            "for right in reading.rights.iter().take(0) {",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "a_reading_stops_at_its_right",
        },
    },
    Mutant {
        title: "отданное до отзыва читают и после него",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/hub/access.rs",
            ".end_without_right(id, |permit| honours(permit).is_ok());",
            ".end_without_right(id, |_| true);",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "what_was_lent_ends_with_the_right",
        },
    },
    Mutant {
        title: "начатая до отзыва работа идёт дальше",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/hub/access.rs",
            "let refusal = honours(permit).err()?;",
            "let refusal = honours(permit).err().filter(|_| false)?;",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "work_ordered_before_the_right_was_taken_stops",
        },
    },
    Mutant {
        title: "подписка на настройки открыта без права",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/events/sight.rs",
            "Topic::Settings => !self.sees(Right::ReadSettings, None),",
            "Topic::Settings => false,",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "a_subscription_hears_nothing_without_the_right",
        },
    },
    Mutant {
        title: "общий срок коннектора права не кончает",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/rights/decide.rs",
            "return refused(Because::Expired);",
            "let _ = refused(Because::Expired);",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--lib"],
            name: "rights::tests::every_combination_of_sources_follows_the_written_order",
        },
    },
    Mutant {
        title: "за непрочитанной папкой решают нижние строки",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/rights/decide.rs",
            "return refused(Because::FolderUnreadable);",
            "continue;",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--lib"],
            name: "rights::tests::several_lines_about_folders_agree_with_the_requests_they_answer",
        },
    },
    Mutant {
        title: "вернувшийся под потолком доделывает начатое",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/hub/entry.rs",
            "self.apply_to(id, &Cause::kernel());",
            "let _ = id;",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "personal"],
            name: "a_returning_client_is_stopped_by_the_limit_it_missed",
        },
    },
    Mutant {
        title: "отзыв не забирает непрочитанное",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/kernel/src/hub/access.rs",
            "self.spent.leave_all(mailbox.revoke(&eyes));",
            "let _ = (&mut mailbox, eyes);",
        )],
        caught: Caught::Test {
            package: "kernel",
            target: &["--test", "roads"],
            name: "unread_news_leave_with_the_right",
        },
    },
    Mutant {
        title: "из протокола пропало событие",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/protocol/src/event.rs",
            "    WindowChanged {\n",
            "    #[serde(rename = \"window_changed_gone\")]\n    WindowChanged {\n",
        )],
        caught: Caught::Language {
            file: "docs/core/protocol.json",
            name: "\"window_changed\"",
        },
    },
    Mutant {
        title: "из программы пропало чтение",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/engine/src/ports/diagnostics.rs",
            "const PHYSICS: &str = \"engine.physics\";",
            "const PHYSICS: &str = \"engine.physics_gone\";",
        )],
        caught: Caught::Language {
            file: "docs/core/program.json",
            name: "\"engine.physics\"",
        },
    },
    Mutant {
        title: "из ответа программы пропало поле, выведенное из типа",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/engine/src/ports/exports/listed.rs",
            "    is_own: bool,\n",
            "    #[serde(skip)]\n    is_own: bool,\n",
        )],
        caught: Caught::Language {
            file: "docs/core/program.json",
            name: "\"is_own\"",
        },
    },
    Mutant {
        title: "из ответа программы пропало поле, которое порт собирает сам",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/engine/src/ports/diagnostics.rs",
            "        \"total_bytes\": usage.whole(),\n",
            "",
        )],
        caught: Caught::Test {
            package: "engine",
            target: &["--lib"],
            name: "ports::tests::diagnostics::records_need_a_deeper_right_than_numbers",
        },
    },
    Mutant {
        title: "кнопка второй дорожки запирает первую: имя дела верное, а адрес чужой",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/ui/timeline/track_header.rs",
            "    let mut request = |state: TrackState| {\n        let track = track.id();\n",
            "    let mut request = |state: TrackState| {\n        static FIRST: std::sync::OnceLock<crate::model::ids::TrackId> =\n            \
             std::sync::OnceLock::new();\n        let track = *FIRST.get_or_init(|| track.id());\n",
        )],
        caught: of_the_app(
            "app::equivalence_tests::controls::rules::the_same_button_of_another_track_takes_its_own",
        ),
    },
    Mutant {
        title: "отмена записи голоса стирает уже сказанное",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/media-engine/src/recording/mod.rs",
            "self.is_cancelled() && !self.has_speech()",
            "self.is_cancelled()",
        )],
        caught: Caught::Test {
            package: "media-engine",
            target: &["--lib"],
            name: "recording::tests::said::a_cancelled_recording_goes_away_only_when_nothing_was_said",
        },
    },
    Mutant {
        title: "копию, которая не сошлась с записью, отдают дублем",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/media-engine/src/recording/shelf.rs",
            "let is_same = copy.repeats(draft);",
            "let is_same = copy.repeats(draft) || true;",
        )],
        caught: Caught::Test {
            package: "media-engine",
            target: &["--lib"],
            name: "recording::writer::tests::a_copy_that_differs_is_never_a_take",
        },
    },
    Mutant {
        title: "окно закрывается, хотя слов о пропавшем голосе никто не видел",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/app/close/voice.rs",
            "if self.has_unseen_voice_trouble() {",
            "if self.has_unseen_voice_trouble() && false {",
        )],
        // Не случайные жизни: в них эту беду ловили по везению, а сюда она приходит всегда.
        caught: of_the_app(
            "app::voice_recording::tests::next_start::words_about_a_loss_are_seen_only_on_the_screen",
        ),
    },
    Mutant {
        title: "собранный кадр со словами о потере считают увиденным",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/app/seen_sign.rs",
            "FrameReports::Given => fate(frame),",
            "FrameReports::Given => FrameFate::Completed,",
        )],
        caught: of_the_app(
            "app::voice_recording::tests::next_start::words_about_a_loss_are_seen_only_on_the_screen",
        ),
    },
    Mutant {
        title: "запись получает постоянное имя без отметки «ещё не в проекте»",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/media-engine/src/recording/shelf.rs",
            "        if !is_ours_there {",
            "        if !is_ours_there || true {",
        )],
        caught: Caught::Test {
            package: "media-engine",
            target: &["--lib"],
            name: "recording::tests::every_call::whenever_the_program_dies_what_the_disk_confirmed_comes_back",
        },
    },
    Mutant {
        title: "сказанное на замолчавшем диске объявлено пропавшим",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/media-engine/src/recording/writer.rs",
            "aside.push((from, from + draft.confirmed()));",
            "aside.push((from, from));",
        )],
        caught: Caught::Test {
            package: "media-engine",
            target: &["--lib"],
            name: "recording::tests::every_call::whatever_one_call_to_the_disk_does_the_words_are_in_a_named_file",
        },
    },
    Mutant {
        title: "готовый файл встаёт и на занятое место",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/free-place/src/lib.rs",
            "RenameFlags::NOREPLACE)",
            "RenameFlags::empty())",
        )],
        caught: Caught::Test {
            package: "free-place",
            target: &["--lib"],
            name: "tests::what_came_at_the_last_moment_stays",
        },
    },
    Mutant {
        title: "файл, который положили на занятое имя, не сверяют перед заменой",
        needs: Needs::Portable,
        changes: &[Change::Rename(
            "crates/document/src/atomic_file.rs",
            "match is_still_claimed(path, &ours) {",
            "match is_still_claimed(path, &ours) || true {",
        )],
        caught: Caught::Test {
            package: "document",
            target: &["--lib"],
            name: "atomic_file::claim_tests::a_file_that_appeared_before_the_move_is_not_replaced",
        },
    },
    Mutant {
        title: "служба не сказала проверке, чем рука решает то же самое",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/session/services/relink.rs",
            ".by_hand([(Place::MAIN, other)])",
            "",
        )],
        caught: of_the_app(
            "session::works::tests::meddling::every_service_says_how_a_hand_decides_the_same",
        ),
    },
    Mutant {
        title: "итог службы ложится поверх решённого рукой",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/session/services/objects/matching.rs",
            "Replaced::of(\"correction\", &own)",
            "Replaced::of(\"correction\", &own.is_some())",
        )],
        caught: of_the_app("session::works::tests::meddling::a_newer_edit_of_the_same_thing_wins"),
    },
    Mutant {
        title: "решение руки цело, а остальное молча не сделано",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/session/services/objects/search.rs",
            "let change = batch.take(EditorCommand::EditTracking(edit))?;",
            "if still.is_some() && to_lay.is_none() { return Ok(()); }\n\
             let change = batch.take(EditorCommand::EditTracking(edit))?;",
        )],
        caught: of_the_app("session::works::tests::reads::every_service_names_all_it_reads"),
    },
    Mutant {
        title: "в корзину уходит запись, которой не показывали",
        needs: Needs::App,
        changes: &[Change::Rename(
            "crates/media-engine/src/recording/unfinished.rs",
            "LastWord::Go if !is_shown =>",
            "LastWord::Go if !is_shown && false =>",
        )],
        caught: of_the_app("session::works::tests::meddling::a_swapped_file_stays_as_it_was_put"),
    },
    Mutant {
        title: "запись уводят из-под проекта, который взял её тем временем",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/session/services/media/unfinished.rs",
            "if held.holds(own) {",
            "if held.holds(own) && false {",
        )],
        caught: of_the_app(
            "session::works::tests::meddling::a_file_the_project_has_taken_is_not_touched",
        ),
    },
    Mutant {
        title: "просьбу сняли, пока отвечал диск, а файл всё равно уходит",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/session/services/media/unfinished.rs",
            "Err(_) => LastWord::CalledOff,",
            "Err(_) => LastWord::Go,",
        )],
        caught: of_the_app("session::works::tests::meddling::a_stopped_work_leaves_nothing"),
    },
    Mutant {
        title: "исполнитель упал, а чтение отвечает «идёт»",
        needs: Needs::App,
        changes: &[Change::Rename(
            "src/session/services/ahead/prepare.rs",
            "if !memory.ahead.postponed.is_lost(key) {",
            "if true || !memory.ahead.postponed.is_lost(key) {",
        )],
        caught: of_the_app(
            "session::works::tests::meddling::fallen::a_worker_fallen_over_its_own_work_is_forgotten_too",
        ),
    },
];

/// Проверка собранного приложения.
const fn of_the_app(name: &'static str) -> Caught {
    Caught::Test {
        package: "fasticreator",
        target: &["--bin", "fasticreator"],
        name,
    }
}

/// Где собирать копию: рядом с обычной сборкой, чтобы зависимости не компилировались каждый раз заново.
struct Workplace {
    tree: PathBuf,
    build: OsString,
}

impl Workplace {
    fn environment(&self) -> [(&str, &OsStr); 3] {
        [
            ("CARGO_TARGET_DIR", &self.build),
            // Отладочные сведения и инкрементальные файлы копии ни к чему, а места занимают в разы больше самой сборки.
            ("CARGO_PROFILE_DEV_DEBUG", OsStr::new("0")),
            ("CARGO_INCREMENTAL", OsStr::new("0")),
        ]
    }
}

/// `copy` кладёт репозиторий в названную папку.
pub fn run(root: &Path, copy: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let base = target_directory(root)?.join("selftest");
    let workplace = Workplace {
        tree: base.join("tree"),
        build: base.join("build").into_os_string(),
    };
    // Остаток прерванного прогона мог быть уже сломанным.
    remove(&workplace.tree)?;
    let outcome = copy(&workplace.tree).and_then(|()| try_mutants(&workplace));
    // Копия нужна только на время прогона, а собранное остаётся следующему.
    remove(&workplace.tree)?;
    outcome
}

fn remove(tree: &Path) -> Result<()> {
    match std::fs::remove_dir_all(tree) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("не удалилась {}", tree.display()))
        }
        _ => Ok(()),
    }
}

pub fn target_directory(root: &Path) -> Result<PathBuf> {
    let done = Command::new(cargo_program())
        .current_dir(root)
        .args(["metadata", "--no-deps", "--format-version", "1", "--locked"])
        .output()
        .context("не запустился cargo metadata")?;
    if !done.status.success() {
        bail!("cargo metadata: {}", done.status);
    }
    let told: serde_json::Value = serde_json::from_slice(&done.stdout)?;
    let folder = told["target_directory"].as_str();
    folder
        .map(PathBuf::from)
        .context("cargo metadata не назвал папку сборки")
}

/// Что сказала проверка о копии.
enum Verdict {
    Green,
    /// Упала так, как и ждали от поломки. Слова — её собственные: у целой копии, где падать не ждали, без них не понять, в чём дело.
    Red(String),
    /// Упала иначе или не дошла до дела: это не доказательство.
    Broken(String),
}

/// Собирается ли здесь приложение: нужны Linux и FFmpeg. В задании `fast` у GitHub его нет, и эти поломки проверяет задание `linux`.
fn can_build_the_app() -> bool {
    let asked = Command::new("pkg-config")
        .args(["--exists", "libavcodec"])
        .status();
    cfg!(target_os = "linux") && asked.is_ok_and(|status| status.success())
}

fn try_mutants(workplace: &Workplace) -> Result<()> {
    let has_app = can_build_the_app();
    let (mutants, unchecked): (Vec<&Mutant>, Vec<&Mutant>) = MUTANTS
        .iter()
        .partition(|mutant| has_app || mutant.needs == Needs::Portable);
    for mutant in &unchecked {
        println!(
            "НЕ ПРОВЕРЕНО (приложению нужны Linux и FFmpeg): {}",
            mutant.title
        );
    }
    for mutant in &mutants {
        match examine(workplace, &mutant.caught)? {
            Verdict::Green => {}
            Verdict::Red(why) => {
                bail!(
                    "целая копия уже красная: {}\n{why}",
                    name_of(&mutant.caught)
                )
            }
            Verdict::Broken(why) => bail!("целая копия: {}: {why}", name_of(&mutant.caught)),
        }
    }
    println!("целая копия зелёная у всех проверок, вношу поломки");
    for mutant in &mutants {
        // Копию после прогона удаляют целиком: возвращать прежнее незачем.
        apply(&workplace.tree, mutant.changes)?;
    }
    let mut failed = 0;
    for mutant in &mutants {
        let check = name_of(&mutant.caught);
        match examine(workplace, &mutant.caught)? {
            Verdict::Red(_) => println!("поймано как надо: {} — {check}", mutant.title),
            Verdict::Green => {
                failed += 1;
                println!("НЕ ПОЙМАНО: {} — {check} зелёная", mutant.title);
            }
            Verdict::Broken(why) => {
                failed += 1;
                println!("НЕ ПОЙМАНО: {} — {check}: {why}", mutant.title);
            }
        }
    }
    if failed > 0 {
        bail!("проверки пропустили поломок: {failed}");
    }
    Ok(())
}

fn name_of(caught: &Caught) -> String {
    match caught {
        Caught::Language { file, .. } => format!("cargo xtask language ({file})"),
        Caught::Test {
            package,
            target,
            name,
        } => format!("cargo test -p {package} {} {name}", target.join(" ")),
    }
}

fn examine(workplace: &Workplace, caught: &Caught) -> Result<Verdict> {
    match caught {
        Caught::Language { file, name } => compare_language(workplace, file, name),
        Caught::Test {
            package,
            target,
            name,
        } => run_test(workplace, package, target, name),
    }
}

fn compare_language(workplace: &Workplace, file: &str, name: &str) -> Result<Verdict> {
    let described = language::ALL
        .iter()
        .find(|described| described.file == file);
    let described = described.with_context(|| format!("нет такого описания: {file}"))?;
    let known = std::fs::read_to_string(workplace.tree.join(file))
        .with_context(|| format!("не прочитался {file}"))?;
    let assembled = language::assembled(&workplace.tree, described, &workplace.environment());
    let assembled = match assembled {
        Ok(assembled) => String::from_utf8(assembled)?,
        Err(error) => return Ok(Verdict::Broken(format!("{error:#}"))),
    };
    if assembled == known {
        return Ok(Verdict::Green);
    }
    let count = |text: &str| text.matches(name).count();
    Ok(if count(&assembled) < count(&known) {
        Verdict::Red(format!("в собранном описании нет {name}"))
    } else {
        Verdict::Broken(format!("описание разошлось, но {name} на месте"))
    })
}

fn run_test(workplace: &Workplace, package: &str, target: &[&str], name: &str) -> Result<Verdict> {
    let done = Command::new(cargo_program())
        .current_dir(&workplace.tree)
        .envs(workplace.environment())
        .args(["test", "--locked", "--package", package])
        .args(target)
        .args(["--", "--exact", name])
        .output()
        .with_context(|| format!("не запустился тест {name}"))?;
    let said = String::from_utf8_lossy(&done.stdout);
    let has = |outcome: &str| said.contains(&format!("test {name} ... {outcome}"));
    Ok(if done.status.success() && has("ok") {
        Verdict::Green
    } else if has("FAILED") {
        // Ниже этой строки — то, что напечатала сама проверка, пока шла.
        let (_, failures) = said.split_once("failures:").unwrap_or_default();
        Verdict::Red(failures.trim().to_owned())
    } else {
        let why = String::from_utf8_lossy(&done.stderr);
        let mut tail: Vec<_> = why.lines().rev().take(20).collect();
        tail.reverse();
        Verdict::Broken(format!("тест не выполнился\n{}", tail.join("\n")))
    })
}
