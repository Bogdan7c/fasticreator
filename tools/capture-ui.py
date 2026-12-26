#!/usr/bin/env python3
"""Native KDE/Wayland evidence; UI zoom is independent of the monitor scale.

Run the built binary in an isolated temporary workspace. Never changes user settings.
"""
import argparse
import json
import subprocess
import tempfile
import time
from pathlib import Path


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def capture(binary, output, fixture, width, height, scale):
    name = f'{fixture}-{width}x{height}-{scale}'
    with tempfile.TemporaryDirectory(prefix='fasticreator-capture-') as temporary:
        root = Path(temporary)
        workspace = root / 'workspace.toml'
        workspace.write_text(f'version = 2\nscale = "{scale}"\n')
        script = root / 'activate.js'
        script.write_text('''for (const window of workspace.windowList()) {
    if (window.caption === "Fasticreator") {
        workspace.activeWindow = window;
        window.frameGeometry = {x: 0, y: 0, width: WIDTH, height: HEIGHT};
    }
}
workspace.cursorPos = {x: 1919, y: 1079};
'''.replace('WIDTH', str(width)).replace('HEIGHT', str(height)))
        with (root / 'process.log').open('w') as log:
            process = subprocess.Popen([str(binary), '--fixture', fixture, '--window',
                                        f'{width}x{height}', '--workspace', str(workspace)],
                                       stdout=log, stderr=log)
            try:
                time.sleep(2)
                if process.poll() is not None:
                    raise RuntimeError((root / 'process.log').read_text())
                plugin = 'fasticreator-evidence'
                run('qdbus6', 'org.kde.KWin', '/Scripting', 'loadScript', str(script), plugin)
                try:
                    run('qdbus6', 'org.kde.KWin', '/Scripting', 'start')
                    time.sleep(1)
                    shot = output / f'{name}.png'
                    run('spectacle', '-b', '-n', '-a', '-e', '-S', '-o', str(shot))
                    actual = run('identify', '-format', '%wx%h', str(shot))
                    if actual != f'{width}x{height}':
                        raise RuntimeError(f'{name}: unexpected capture {actual}')
                finally:
                    run('qdbus6', 'org.kde.KWin', '/Scripting', 'unloadScript', plugin)
            finally:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
    return dict(file=shot.name, fixture=fixture, pixels=[width, height], ui_zoom=scale,
                system_scale=1, os='Linux KDE/Wayland', capture='Spectacle active window')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--binary', type=Path, default=Path('target/debug/fasticreator'))
    parser.add_argument('--fixtures', nargs='+', default=['empty', 'demo'])
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    support = run('qdbus6', 'org.kde.KWin', '/KWin', 'supportInformation')
    (output / 'desktop.txt').write_text(support)
    if 'Scale: 1\n' not in support:
        raise RuntimeError('This protocol requires a monitor scale of 1')
    records = []
    for fixture in args.fixtures:
        for width, height in [(1360, 780), (1366, 768), (1200, 640), (1920, 1080)]:
            for scale in [100, 125, 150]:
                record = capture(args.binary.resolve(), output, fixture, width, height, scale)
                records.append(record)
                print(record['file'], flush=True)
                (output / 'manifest.json').write_text(json.dumps(records, indent=2) + '\n')


if __name__ == '__main__':
    main()
