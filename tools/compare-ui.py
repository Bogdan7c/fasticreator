#!/usr/bin/env python3
"""Compare equal-sized native before/after without scaling reference images."""
import argparse
import json
import subprocess
from pathlib import Path


def compare(before, after, directory):
    directory.mkdir(parents=True, exist_ok=True)
    sizes = [subprocess.check_output(['identify', '-format', '%wx%h', str(path)], text=True)
             for path in [before, after]]
    if sizes[0] != sizes[1]:
        raise RuntimeError(f'Unequal capture sizes: {before}: {sizes}')
    result = subprocess.run(['magick', 'compare', '-metric', 'AE', str(before), str(after),
                             str(directory / after.name)], capture_output=True, text=True)
    if result.returncode not in [0, 1]:
        raise RuntimeError(result.stderr)
    overlay = directory / f'{after.stem}-overlay.png'
    subprocess.run(['magick', str(before), str(after), '-evaluate-sequence', 'mean', str(overlay)], check=True)
    return dict(file=after.name, pixels=sizes[0], ae_metric=result.stderr.strip(),
                diff=after.name, overlay=overlay.name)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('root', type=Path)
    args = parser.parse_args()
    records = []
    for after in sorted((args.root / 'after').glob('*.png')):
        before = args.root / 'before' / after.name
        if not before.is_file():
            raise RuntimeError(f'Missing before: {before}')
        records.append(compare(before, after, args.root / 'comparisons'))
    (args.root / 'comparisons' / 'manifest.json').write_text(json.dumps(records, indent=2) + '\n')


if __name__ == '__main__':
    main()
