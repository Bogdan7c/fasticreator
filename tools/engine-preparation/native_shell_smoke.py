#!/usr/bin/env python3
"""S19 native smoke на KDE/Wayland: UI, resize одного окна и чистое закрытие.

Запускать после cargo build. Изолированные workspace settings не меняют настройки
владельца. Новый default host проверяется без FASTICREATOR_HOST override.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

PROJECT_ROOT = Path(__file__).resolve().parents[2]
EVIDENCE_ROOT = PROJECT_ROOT / 'docs/engine-preparation/evidence/S19'
BINARY = PROJECT_ROOT / 'target/debug/fasticreator'
CAPTURE_SIZES = [(1360, 780), (1280, 720)]
STARTUP_WAIT_SECONDS = 2
RESIZE_WAIT_SECONDS = 1
CLOSE_TIMEOUT_SECONDS = 8


def desktop_command(*arguments):
    return subprocess.check_output(arguments, text=True).strip()


def apply_kwin_script(source):
    # Script существует до unload; отдельный plugin не затрагивает пользовательские scripts.
    with tempfile.NamedTemporaryFile(mode='w', suffix='.js') as script:
        script.write(source)
        script.flush()
        plugin = 'fasticreator-s19-smoke'
        desktop_command('qdbus6', 'org.kde.KWin', '/Scripting', 'loadScript', script.name, plugin)
        try:
            desktop_command('qdbus6', 'org.kde.KWin', '/Scripting', 'start')
            time.sleep(0.5)
        finally:
            desktop_command('qdbus6', 'org.kde.KWin', '/Scripting', 'unloadScript', plugin)


def capture_resized_window(process, fixture, width, height):
    apply_kwin_script('''for (const window of workspace.windowList()) {
    if (window.caption === "Fasticreator") {
        workspace.activeWindow = window;
        window.frameGeometry = {x: 0, y: 0, width: WIDTH, height: HEIGHT};
    }
}
workspace.cursorPos = {x: 1919, y: 1079};
'''.replace('WIDTH', str(width)).replace('HEIGHT', str(height)))
    time.sleep(RESIZE_WAIT_SECONDS)
    screenshot = EVIDENCE_ROOT / f'{fixture}-{width}x{height}.png'
    desktop_command('spectacle', '-b', '-n', '-a', '-e', '-S', '-o', str(screenshot))
    actual_size = desktop_command('identify', '-format', '%wx%h', str(screenshot))
    if actual_size != f'{width}x{height}' or process.poll() is not None:
        raise RuntimeError(f'{fixture}: resize/capture failed: {actual_size}, exit={process.poll()}')
    return dict(fixture=fixture, file=screenshot.name, pixels=[width, height],
                same_process_resize=True, host=os.environ.get('FASTICREATOR_HOST', 'native-default'),
                clean_close=True)


def capture_fixture(fixture):
    with tempfile.TemporaryDirectory(prefix='fasticreator-s19-') as temporary:
        workspace = Path(temporary) / 'workspace.toml'
        workspace.write_text('version = 2\nscale = "100"\n')
        with (EVIDENCE_ROOT / f'{fixture}-native.log').open('w') as log:
            process = subprocess.Popen(
                [str(BINARY), '--fixture', fixture, '--window', '1360x780',
                 '--workspace', str(workspace)], env=os.environ.copy(), stdout=log, stderr=log)
            try:
                time.sleep(STARTUP_WAIT_SECONDS)
                if process.poll() is not None:
                    raise RuntimeError(f'{fixture}: startup exited {process.returncode}')
                captures = [capture_resized_window(process, fixture, width, height)
                            for width, height in CAPTURE_SIZES]
                apply_kwin_script('''for (const window of workspace.windowList()) {
    if (window.caption === "Fasticreator") window.closeWindow();
}''')
                process.wait(timeout=CLOSE_TIMEOUT_SECONDS)
                if process.returncode != 0:
                    raise RuntimeError(f'{fixture}: orderly close exited {process.returncode}')
                return captures
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=CLOSE_TIMEOUT_SECONDS)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()


def main():
    EVIDENCE_ROOT.mkdir(parents=True, exist_ok=True)
    if os.environ.get('FASTICREATOR_HOST') not in (None, 'native'):
        raise RuntimeError('S19 smoke requires native/default host')
    desktop = desktop_command('qdbus6', 'org.kde.KWin', '/KWin', 'supportInformation')
    (EVIDENCE_ROOT / 'desktop.txt').write_text(desktop)
    if 'Scale: 1\n' not in desktop:
        raise RuntimeError('This capture protocol requires monitor scale 1')
    captures = []
    # Native captures нельзя перекрывать: active-window screenshot должен принадлежать fixture.
    for fixture in ['empty', 'demo']:
        captures.extend(capture_fixture(fixture))
    (EVIDENCE_ROOT / 'native-smoke.json').write_text(json.dumps(captures, indent=2) + '\n')
    print(json.dumps(captures))


if __name__ == '__main__':
    main()
