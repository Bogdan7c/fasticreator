"""Подставные сборки: программы на Python, которые отвечают на то же, что настоящие, но с заранее известной скоростью."""
import stat
import sys
from pathlib import Path

HEAD = f"#!{sys.executable}\n"

# Замер сцены. Шум у него свой у каждого прогона, но всегда одинаковый от запуска всех проверок к запуску.
ENGINE = '''
import json, os, random, sys
from pathlib import Path
home = Path(os.environ["XDG_CACHE_HOME"])
told = Path(__file__).with_name("runs")
runs = told.read_text().splitlines() if told.exists() else []
is_hot = (home / "ready").exists()
(home / "ready").touch()
told.write_text("\\n".join([*runs, "hot" if is_hot else "cold"]))
with open(Path(__file__).parent.parent / "order", "a") as order:
    order.write(Path(__file__).parent.name + "\\n")
if "export_task" in sys.argv[1]:
    task = {"film": os.environ["FASTICREATOR_COST_FILM"]}
    Path(os.environ["FASTICREATOR_COST_TASK"]).write_text(json.dumps(task))
    sys.exit()
chance = random.Random(f"{Path(__file__).parent.name}-{len(runs)}")
slower = SLOWER * (1 + float(os.environ.get("FASTICREATOR_COST_SLOWER", 0)) / 100)
def spread(middle):
    own = middle * slower * chance.gauss(1, NOISE)
    return {"p50": own, "p95": own * 1.2, "p99": own * 1.4, "max": own * 2, "count": 240}
if TROUBLE:
    print("видеокарта пропала", file=sys.stderr)
    sys.exit(7)
numbers = {"scene": "fake", "ready": spread(80 if is_hot else 400), "first": spread(40)}
if "frame" in os.environ.get("FASTICREATOR_COST_PARTS", "frame"):
    numbers |= {name: spread(middle) for name, middle in {"frame": 9, "frame_cpu": 3, "play": 10, "command": 0.02}.items()}
    numbers |= {"frame_late": 0, "frame_broken": BROKEN, "play_missed": MISSED, "play_shown": 180 - MISSED}
    if COPIES:
        numbers |= {"copies": 480, "copied_mb": 12.5}
if "beside_a_branch" in sys.argv[1]:
    numbers = {"scene": "branches", "closed": spread(20), "open": spread(20 + PANEL), "open_first": spread(300)}
elif os.environ.get("FASTICREATOR_COST_PARTS") == "new":
    if not COPIES:
        sys.exit("прежняя сборка этого не знает")
    numbers |= {"drag_format": spread(FORMAT), "drag_look": spread(1)}
print("running 1 test")
print("COST " + json.dumps(numbers))
'''

# Готовая программа: помощник экспорта, список коннекторов и служба.
PROGRAM = '''
import json, os, socket, sys, threading, time
from pathlib import Path
POLL, HOLD = POLLING, HOLDING
if sys.argv[1] == "--export-helper":
    task = json.loads(sys.stdin.readline())
    print('{"progress":0.5}')
    Path(task["film"]).write_bytes(b"film")
    print('"finished"')
    sys.exit()
if sys.argv[1] == "--connectors":
    print("connector: fake-1a2b3c\\nsecret: fcreator_fake")
    sys.exit()
lock = threading.Lock()
revision = 1
def serve(guest):
    global revision
    lines = guest.makefile("r")
    say = lambda message: guest.sendall((json.dumps(message) + "\\n").encode())
    knock = json.loads(lines.readline())
    lines.readline()
    if knock["secret"] != "fcreator_fake":
        say({"type": "refused", "refusal": {"code": "forbidden"}})
        return
    say({"type": "welcome", "client": 1})
    if POLL:
        threading.Thread(target=poll, daemon=True).start()
    for line in lines:
        asked = json.loads(line)
        kind = {"situation": "situation", "subscribe": "subscribed", "read": "page"}.get(asked["do"], "receipt")
        with lock:
            time.sleep(HOLD)
            revision += kind == "receipt"
        # Событие между ответами: клиент обязан его пропустить.
        say({"type": "event", "number": revision})
        say({"type": kind, "id": asked["id"], "situation": {"event": 1, "revision": revision}, "receipt": {"revision": revision}})
def poll():
    while True:
        time.sleep(0.01)
if RESTLESS:
    threading.Thread(target=poll, daemon=True).start()
if "--stdin" in sys.argv:
    sys.stdin.read()
    sys.exit()
folder = Path(os.environ["XDG_RUNTIME_DIR"]) / "fasticreator"
folder.mkdir(exist_ok=True)
address = folder / f"editor-{os.getpid()}.sock"
door = socket.socket(socket.AF_UNIX)
door.bind(str(address))
door.listen()
import signal
def leave(*_):
    address.unlink()
    os._exit(0)
signal.signal(signal.SIGTERM, leave)
while True:
    threading.Thread(target=serve, args=(door.accept()[0],), daemon=True).start()
'''


def script(file, text, **values):
    for name, value in values.items():
        text = text.replace(name.upper(), repr(value))
    file.write_text(HEAD + text, encoding="utf-8")
    file.chmod(file.stat().st_mode | stat.S_IXUSR)


def build(folder, name, slower=1.0, noise=0.002, missed=0, broken=0, copies=True, panel=0.5, format=5, trouble=False, polling=False, restless=False, holding=0.0):
    """Папка сборки, какой её складывает `build.sh`."""
    own = Path(folder) / name
    own.mkdir()
    for file in ("engine-tests", "window-tests"):
        script(own / file, ENGINE, slower=slower, noise=noise, missed=missed, broken=broken, copies=copies, panel=panel, format=format, trouble=trouble)
    script(own / "program", PROGRAM, polling=polling, restless=restless, holding=holding)
    return own


class AlwaysTime:
    def has_time(self):
        return True


class NoTime:
    def has_time(self):
        return False
