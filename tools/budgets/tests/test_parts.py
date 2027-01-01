import json
import tempfile
import unittest
from pathlib import Path

import crowd
import idle
import observing
from guest import Guest, Service, let_in
from homes import Home
from limits import DISK
from probe import Unmeasured
from report import DERIVED, FINE, RED, UNKNOWN, UNPROVEN, Report, Section, Row, told
from scenes import Scene
from stats import FEWEST_BLOCKS, Block, Interval
from tests.fakes import AlwaysTime, NoTime, build
from versions import Build, Pace, Versions, share_row


class Stand(unittest.TestCase):
    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.folder = Path(place.name)
        project = self.folder / "scene.fcut"
        project.write_text("{}")
        self.scene = Scene("scene", "сцена", project)
        self.homes = {}

    def home(self, name):
        self.homes[name] = home = Home(self.folder / f"home-{name}")
        self.addCleanup(home.close)
        return home

    def versions(self, clock=None, pace=None, **new):
        builds = tuple(
            Build(name, build(self.folder, name, **keys)).check()
            for name, keys in (("before", {"copies": False}), ("after", new))
        )
        homes = {own.name: self.home(own.name) for own in builds}
        return Versions(builds, homes, pace or Pace(most_blocks=FEWEST_BLOCKS), clock or AlwaysTime())

    def order(self):
        return (self.folder / "order").read_text().split()


def row(section, key):
    return next(own for own in section.rows if own.key == key)


class BeforeAndAfter(Stand):
    def test_equal_programs_have_no_difference(self):
        section = self.versions().scene(self.scene)
        frame = row(section, "frame.p50")
        self.assertEqual(frame.verdict, FINE, frame)
        self.assertIn("разницы нет", frame.note)
        self.assertEqual([own.key for own in section.rows if own.verdict == RED], [])

    def test_a_program_slowed_by_three_percent_is_seen(self):
        section = self.versions(slower=1.03).scene(self.scene)
        frame = row(section, "frame.p50")
        self.assertEqual(frame.verdict, RED, frame)
        self.assertAlmostEqual(frame.change["middle"], 3, delta=0.5)
        # Три процента от двадцати микросекунд человеку безразличны, и это сказано.
        edit = row(section, "command.p50")
        self.assertEqual(edit.verdict, FINE, edit)
        self.assertIn("сотой доли кадра", edit.note)
        self.assertEqual(edit.limit, "≤ +0.1 мс")

    def test_runs_go_in_turns(self):
        self.versions().scene(self.scene)
        warm, runs = self.order()[:2], self.order()[2:]
        self.assertEqual(warm, ["before", "after"])
        one, other = ["before", "after", "after", "before"], ["after", "before", "before", "after"]
        # Последними, отдельно от пар, — запуски того, что умеет одна нынешняя.
        self.assertEqual(runs, (one + other) * (FEWEST_BLOCKS // 2) + ["after"] * FEWEST_BLOCKS)

    def test_an_unproven_row_makes_the_run_longer(self):
        noisy = self.versions(noise=0.05, pace=Pace(most_blocks=FEWEST_BLOCKS + 2))
        section = noisy.scene(self.scene)
        self.assertEqual(len(self.order()), 2 + 4 * (FEWEST_BLOCKS + 2) + FEWEST_BLOCKS)
        self.assertEqual(row(section, "frame.p50").verdict, UNPROVEN)

    def test_out_of_time_means_not_proven(self):
        section = self.versions(NoTime()).scene(self.scene)
        self.assertEqual(len(self.order()), 2 + 4 + 1)
        frame = row(section, "frame.p50")
        self.assertEqual((frame.verdict, frame.change), (UNPROVEN, None))
        self.assertIn("мало прогонов", frame.note)

    def test_lost_frames_are_counted(self):
        section = self.versions(missed=9).scene(self.scene)
        self.assertEqual(row(section, "play_missed").verdict, RED)
        self.assertEqual(row(section, "frame_late").verdict, FINE)

    def test_nothing_is_a_share_of_zero(self):
        """Прежняя ничего не писала на диск: разницу говорят в мегабайтах, а не в процентах от нуля."""
        written = row(self.versions().scene(self.scene), "frame_late")
        self.assertEqual((written.before, written.change_unit), (0, "% кадров"))
        nothing = [Block((0.0, 0.0), (3.0, 3.0))] * FEWEST_BLOCKS
        own = share_row(nothing, "written_mb", "записано", "МБ", lambda value: value, DISK)
        self.assertEqual((own.change_unit, own.change["middle"], own.limit), ("МБ", 3.0, "—"))

    def test_a_scene_without_its_film_is_named(self):
        """Видео не прочиталось: числа вышли бы красивыми, но не об этой сцене."""
        self.assertEqual(row(self.versions(broken=240).scene(self.scene), "frame_broken").verdict, RED)

    def test_a_whole_scene_is_fine(self):
        self.assertEqual(row(self.versions().scene(self.scene), "frame_broken").verdict, FINE)

    def test_a_step_longer_than_a_frame_is_seen(self):
        """Прежний замер этого шага не знал, поэтому судят само число."""
        section = self.versions(format=60).scene(self.scene)
        self.assertEqual(row(section, "drag_format.p95").verdict, RED)
        self.assertEqual(row(section, "drag_look.p95").verdict, FINE)

    def test_a_heavy_panel_is_seen(self):
        self.assertEqual(row(self.versions(panel=5).branches(), "branches_extra").verdict, RED)

    def test_a_light_panel_is_fine(self):
        self.assertEqual(row(self.versions().branches(), "branches_extra").verdict, FINE)

    def test_what_the_old_program_cannot_say_is_not_zero(self):
        copies = row(self.versions().scene(self.scene), "copies")
        self.assertEqual((copies.before, copies.after), (None, 480))
        self.assertIn("неизвестно", copies.note)

    def test_cold_and_hot_are_told_apart(self):
        section = self.versions().start(self.scene)
        self.assertGreater(row(section, "cold_ready").after, 300)
        self.assertLess(row(section, "hot_ready").after, 100)
        runs = (self.folder / "after" / "runs").read_text().split()
        cold = 2 * FEWEST_BLOCKS
        self.assertEqual(set(runs[:cold]), {"cold"})
        self.assertEqual(set(runs[cold:]), {"hot"})

    def test_a_broken_program_is_named(self):
        with self.assertRaisesRegex(Unmeasured, "видеокарта пропала"):
            self.versions(trouble=True).scene(self.scene)

    def test_the_film_is_written_by_the_ready_program(self):
        section = self.versions().export(self.scene, self.folder)
        self.assertGreater(row(section, "export_time").after, 0)
        self.assertEqual((self.folder / "after.mp4").read_bytes(), b"film")


class Doors(Stand):
    def quiet(self, **keys):
        program = build(self.folder, "own", **keys) / "program"
        watched = idle.Quiet(settling=0.1, watched=0.3)
        return idle.measure(program, self.home("own"), self.scene.file, watched, AlwaysTime())

    def test_silent_guests_cost_nothing(self):
        section = self.quiet()
        for state in ("closed", "empty", "one", "five"):
            self.assertEqual(row(section, f"idle_wakes.{state}").verdict, FINE, row(section, f"idle_wakes.{state}"))

    def test_polling_is_seen(self):
        section = self.quiet(polling=True)
        self.assertEqual(row(section, "idle_wakes.empty").verdict, FINE)
        for state, least in (("one", 20), ("five", 100)):
            wakes = row(section, f"idle_wakes.{state}")
            self.assertEqual(wakes.verdict, RED, wakes)
            self.assertGreater(wakes.after, least)

    def test_a_restless_program_is_named(self):
        """Служба без клиентов сама не спит: виден и предел на всю программу, и чей это поток."""
        wakes = row(self.quiet(restless=True), "idle_wakes.closed")
        self.assertEqual(wakes.verdict, RED, wakes)
        self.assertRegex(wakes.note, r"просыпались .+ \d\d")

    def crowd(self, **keys):
        program = build(self.folder, "own", **keys) / "program"
        return crowd.measure(program, self.home("own"), self.scene, AlwaysTime(), edits=6, step=0)

    def test_everybody_is_answered(self):
        section = self.crowd()
        names = {own.key.split(".")[0] for own in section.rows}
        self.assertEqual(names, {"crowd_edit", "crowd_read", "crowd_undo"})
        self.assertGreater(row(section, "crowd_edit.1.p50").after, 0)

    def test_a_program_that_makes_guests_queue_is_seen(self):
        section = self.crowd(holding=0.008)
        # Один в этой очереди не стоит. Что он уложился, на занятой машине не обещают, но виноватым его не назовут.
        self.assertNotEqual(row(section, "crowd_edit.1.p99").verdict, RED, row(section, "crowd_edit.1.p99"))
        self.assertEqual(row(section, "crowd_edit.5.p99").verdict, RED, row(section, "crowd_edit.5.p99"))

    def test_a_stranger_is_turned_away(self):
        program, home = build(self.folder, "own") / "program", self.home("own")
        environment, settings = home.environment(), home.folder / "workspace.toml"
        connector, _ = let_in(program, environment, settings)
        with Service(program, environment, settings, self.scene.file, door=True) as service:
            with self.assertRaisesRegex(Unmeasured, "не пустила"):
                Guest(service.address, connector, "fcreator_guess", "Stranger")


class Observing(unittest.TestCase):
    @staticmethod
    def told(extra):
        wave = [100 + (number % 3) * 0.5 for number in range(16)]
        state = lambda more: {
            **{name: [own + more for own in wave] for name in ("picture_us", "sound_us", "frame_us", "frame_tail_us")},
            "card_us": [],
            "records": [2.0] * 16,
        }
        states = {name: state(more) for name, more in extra.items()}
        return {"frame_us": 33_333.0, "states": states, "mark_ns": {"off": 1.0, "telemetry": 46.0}}

    def test_the_price_is_a_share_of_the_frame(self):
        rows = observing.rows(self.told({"off": 0, "events": 10, "telemetry": 500, "capture": 2_000}))
        found = {own.key: own for own in rows}
        self.assertEqual(found["events.picture_us"].verdict, FINE)
        self.assertEqual(found["telemetry.picture_us"].verdict, RED)
        self.assertAlmostEqual(found["telemetry.picture_us"].change["middle"], 1.5, delta=0.01)
        self.assertEqual(found["telemetry_alone.picture_us"].known, DERIVED)
        # Захвату замедлять разрешено: его цену показывают, а не судят.
        self.assertEqual(found["capture.picture_us"].limit, "—")
        self.assertNotIn("events.card_us", found)


class Words(unittest.TestCase):
    def test_the_table_and_the_json_tell_the_same(self):
        with tempfile.TemporaryDirectory() as folder:
            file, said = Path(folder) / "deep" / "budgets.json", []
            report = Report({"процессор": "проверочный"}, file, said.append)
            report.add(Section("часть", [Row("a", "кадр | окна", before=1.5, after=1.6, limit="≤ +1 %", verdict=RED, note="хуже")]))
            report.add(Section("другая", trouble="не хватило времени"))
            self.assertEqual((report.count(RED), report.troubles), (1, 1))
            self.assertEqual(report.named(RED), ["часть — кадр | окна"])
            table = "\n".join(said)
            self.assertIn("| кадр \\| окна | 1.5 мс | 1.6 мс | — | — | измерено | ≤ +1 % | **ПРЕВЫШЕН** | хуже |", table)
            self.assertIn("Не измерено: не хватило времени.", table)
            read = json.loads(file.read_text())
            self.assertEqual(read["sections"][0]["rows"][0]["after"], 1.6)
            self.assertEqual(read["sections"][1]["trouble"], "не хватило времени")

    def test_numbers_are_short(self):
        cases = {0.0: "0", -0.0001: "0", 0.0123: "0.012", 1.504: "1.5", 16.66: "16.7", 1234.5: "1234", 100.0: "100"}
        for value, words in cases.items():
            self.assertEqual(told(value), words)
        self.assertEqual(told(None), "?")

    def test_unknown_is_a_question_and_not_a_zero(self):
        self.assertEqual(Row("a", "видеокарта", known=UNKNOWN).cells()[1:3], ["?", "?"])

    def test_a_ceiling_is_judged_by_the_worst_of_the_interval(self):
        from limits import CROWD
        from report import measured

        verdicts = [measured("a", "a", "мс", Interval(*own), CROWD).verdict for own in ((1, 2, 3), (10, 15, 20), (17, 18, 19))]
        self.assertEqual(verdicts, [FINE, UNPROVEN, RED])


if __name__ == "__main__":
    unittest.main()
