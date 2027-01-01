import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

import probe
from homes import Home, files_of


def python(words, **keys):
    return probe.run([sys.executable, "-c", words], dict(os.environ), keys.pop("limit", 30), **keys)


class Probe(unittest.TestCase):
    def test_work_and_memory_are_counted_from_outside(self):
        busy = python("import time\nheld = bytearray(80 << 20)\nend = time.process_time() + 0.4\nwhile time.process_time() < end: pass")
        still = python("import time; time.sleep(0.4)")
        self.assertGreater(busy.processor, 0.4)
        self.assertLess(still.processor, 0.3)
        self.assertGreater(busy.memory_mb, 80)
        self.assertLess(still.memory_mb, 80)
        self.assertGreater(still.seconds, 0.4)

    def test_the_line_told_is_heard_and_the_channel_stays_open(self):
        words = "import select, sys\nprint(sys.stdin.readline().strip())\nprint(select.select([sys.stdin], [], [], 0.2)[0])"
        self.assertEqual(python(words, told="task\n").output, "task\n[]\n")

    def test_a_late_program_goes_with_everything_it_started(self):
        with tempfile.TemporaryDirectory() as folder:
            mark = Path(folder) / "child"
            words = (
                "import subprocess, sys, time\n"
                f"child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])\n"
                f"open({str(mark)!r}, 'w').write(str(child.pid))\ntime.sleep(60)"
            )
            neighbour = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
            try:
                with self.assertRaisesRegex(probe.Unmeasured, "не уложилась"):
                    python(words, limit=4)
                child = int(mark.read_text())
                gone = time.monotonic() + 5
                while Path(f"/proc/{child}/status").exists() and "Z (" not in Path(f"/proc/{child}/status").read_text():
                    self.assertLess(time.monotonic(), gone, "потомок остался")
                    time.sleep(0.02)
                self.assertIsNone(neighbour.poll(), "чужую программу не трогают")
            finally:
                neighbour.kill()
                neighbour.wait()

    def test_a_stopped_tool_takes_its_program_along(self):
        """Замер остановили снаружи: ни программы, которую он запустил, ни временных папок после него не остаётся."""
        with tempfile.TemporaryDirectory() as folder:
            place = Path(folder)
            (place / "one").mkdir()
            words = f"import os, time; open({str(place / 'pid')!r}, 'w').write(str(os.getpid())); time.sleep(60)"
            for name in ("program", "engine-tests", "window-tests"):
                (place / "one" / name).write_text(f"#!{sys.executable}\n{words}\n")
                (place / "one" / name).chmod(0o755)
            tool = Path(probe.__file__).parent
            told = [sys.executable, "-B", str(tool), "--before", str(place / "one"), "--after", str(place / "one")]
            told += ["--only", "window", "--work", str(place / "work"), "--json", str(place / "a.json")]
            runtime = {**os.environ, "TMPDIR": str(place)}
            own = subprocess.Popen(told, env=runtime, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            until = time.monotonic() + 30
            while not (place / "pid").exists() or not (place / "pid").read_text():
                self.assertLess(time.monotonic(), until, "программу так и не запустили")
                time.sleep(0.02)
            # `timeout` просит дважды: саму программу и всю её группу. Вторая просьба не должна оборвать уборку.
            while own.poll() is None:
                self.assertLess(time.monotonic(), until, "замер не остановился")
                own.terminate()
                time.sleep(0.001)
            self.assertNotEqual(own.returncode, 0)
            self.assertFalse(Path(f"/proc/{(place / 'pid').read_text()}").exists(), "программа осталась")
            self.assertEqual([*(place / "work").iterdir(), *place.glob("fb-*")], [], "остались папки")

    def test_a_failure_brings_its_words(self):
        with self.assertRaisesRegex(probe.Unmeasured, "код 3; карта пропала"):
            python("import sys; print('карта пропала', file=sys.stderr); sys.exit(3)")

    def test_a_program_that_polls_is_told_from_a_sleeping_one(self):
        words = "import time\nwhile True: time.sleep({})"
        told = []
        for pause in ("0.01", "60"):
            own = subprocess.Popen([sys.executable, "-c", words.format(pause)])
            try:
                time.sleep(0.5)
                told.append(probe.watch(own.pid, 1.0))
            finally:
                own.kill()
                own.wait()
        polling, sleeping = told
        self.assertGreater(polling.wakes, 30)
        self.assertLess(sleeping.wakes, 1)
        self.assertGreater(polling.processor_ms, sleeping.processor_ms)
        name, often = next(iter(polling.awake.items()))
        self.assertTrue(name.startswith("python"), name)
        self.assertGreater(often, 30)

    def test_the_driver_is_asked_once_per_client(self):
        """Два дескриптора одного клиента не удваивают ни времени, ни памяти, а уменьшившийся счётчик времени не отнимает."""
        with tempfile.TemporaryDirectory() as folder:
            own = Path(folder) / "77"
            for name in ("fd", "fdinfo"):
                (own / name).mkdir(parents=True)

            def tell(descriptor, client, card, video, memory):
                (own / "fdinfo" / descriptor).write_text(
                    f"pos:\t0\ndrm-client-id:\t{client}\ndrm-engine-gfx:\t{card} ns\ndrm-engine-capacity-gfx:\t2\n"
                    f"drm-engine-dec:\t{video} ns\ndrm-memory-vram:\t{memory} KiB\ndrm-memory-gtt: \t1024 KiB\n"
                )

            for descriptor in ("5", "6", "9"):
                (own / "fd" / descriptor).symlink_to("/dev/dri/renderD128")
            (own / "fd" / "7").symlink_to("/dev/null")
            tell("5", 14, 2_000_000_000, 500_000_000, 2048)
            tell("6", 14, 2_000_000_000, 500_000_000, 2048)
            tell("9", 15, 1_000_000_000, 0, 1024)
            before, probe.PROC = probe.PROC, folder
            try:
                card = probe.CardWatch()
                card.look([77])
                tell("9", 15, 3_000_000_000, 0, 512)
                card.look([77])
            finally:
                probe.PROC = before
            self.assertEqual(card.seconds(), {"gfx": 5.0, "dec": 0.5})
            self.assertEqual(card.peak_mb, 5.0)


class Homes(unittest.TestCase):
    def test_nothing_of_the_person_is_seen(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Home(Path(folder) / "one")
            told = home.environment(COST=1)
            for name in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
                self.assertTrue(told[name].startswith(folder), name)
            self.assertNotEqual(told["XDG_RUNTIME_DIR"], os.environ.get("XDG_RUNTIME_DIR"))
            self.assertLess(len(told["XDG_RUNTIME_DIR"]), 60, "адрес сокета короткий")
            self.assertEqual((told["FASTICREATOR_GPU_CHECK"], told["FASTICUT_GPU_CHECK"], told["COST"]), ("0", "0", "1"))
            runtime = home.runtime
            home.close()
            self.assertFalse(runtime.exists())

    def test_a_cold_cache_is_empty_and_the_files_are_whole(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Home(Path(folder) / "one")
            film = Path(folder) / "film.mp4"
            film.write_bytes(b"film" * 5_000)
            project = Path(folder) / "one.fcut"
            project.write_text(f'{{"path": "{film}", "again": {{"path": "{film}"}}, "lost": {{"path": "/nowhere"}}}}')
            self.assertEqual(files_of(project), [project, film])
            ready = Path(home.environment()["XDG_CACHE_HOME"]) / "ready"
            ready.touch()
            home.cool_down(*files_of(project))
            self.assertFalse(ready.exists())
            self.assertTrue(ready.parent.is_dir())
            self.assertEqual(film.read_bytes(), b"film" * 5_000)
            home.close()


if __name__ == "__main__":
    unittest.main()
