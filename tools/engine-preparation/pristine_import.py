#!/usr/bin/env python3
"""Воспроизводимый S02: импорт Git blobs и проверка неизменённого baseline."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parents[2]
COMMIT = "a6d0c0d2d876c7916e6346c79fd7be9684d45b67"
EVIDENCE = ROOT / "docs/engine-preparation/evidence"
MANIFEST = EVIDENCE / "S02-pristine-provenance.json"
REFERENCE = "docs/engine-preparation/reference/fastiplayer"
PATCHES = (
    "cros-codecs", "cros-libva", "symphonia-format-caf",
    "symphonia-format-isomp4", "symphonia-format-mkv",
    "symphonia-codec-aac", "wayland-scanner",
)
ROOT_REFERENCES = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "LICENSE",
    "clippy.toml", "deny.toml", "deny.warnings.toml",
    "docs/dependency-patches.toml",
)


def git(donor, *arguments):
    """Читаем только object database: рабочее дерево донора не источник."""
    return subprocess.check_output(["git", "-C", str(donor), *arguments])


def selected_blobs(donor):
    graph = json.loads((EVIDENCE / "S01-dependency-graph.json").read_text())
    if graph["source_commit"] != COMMIT or len(graph["packages"]) != 24:
        raise ValueError("S01 graph не соответствует pinned closure")
    directories = [str(Path(p["manifest"]).parent) for p in graph["packages"].values()]
    directories += [f"crates/{name}-patch" for name in PATCHES]
    tree = git(donor, "ls-tree", "-r", "-z", COMMIT, "--", *directories, *ROOT_REFERENCES)
    records = []
    for entry in tree.split(b"\0"):
        if not entry:
            continue
        metadata, encoded_path = entry.split(b"\t", 1)
        mode, kind, blob = metadata.decode().split()
        source = encoded_path.decode()
        # Symlinks/submodules требуют отдельного решения, не превращаем их в файлы.
        if kind != "blob" or mode not in ("100644", "100755"):
            raise ValueError(f"Неподдерживаемый Git entry: {source}")
        destination = source if source.startswith("crates/") else f"{REFERENCE}/{source}"
        records.append({"source_path": source, "destination_path": destination,
                        "git_blob": blob, "git_mode": mode})
    for directory in directories:
        if not any(r["source_path"] == f"{directory}/Cargo.toml" for r in records):
            raise ValueError(f"Нет manifest: {directory}")
    if not all(any(r["source_path"] == p for r in records) for p in ROOT_REFERENCES):
        raise ValueError("Неполный набор reference files")
    return sorted(records, key=lambda record: record["source_path"])


def blob_contents(donor, records):
    """Один batch читает точные blobs; длина сохраняет бинарные fixtures без потерь."""
    request = "".join(f"{r['git_blob']}\n" for r in records).encode()
    output = subprocess.run(
        ["git", "-C", str(donor), "cat-file", "--batch"],
        input=request, stdout=subprocess.PIPE, check=True,
    ).stdout
    offset = 0
    for record in records:
        header_end = output.index(b"\n", offset)
        blob, kind, size = output[offset:header_end].decode().split()
        if blob != record["git_blob"] or kind != "blob":
            raise ValueError("cat-file вернул неожиданный object")
        offset = header_end + 1
        size = int(size)
        yield record, output[offset:offset + size]
        offset += size + 1
    if offset != len(output):
        raise ValueError("Лишние байты в cat-file batch")


def store_or_check(path, content, mode, extract):
    # Повторный импорт не затирает ни пользовательскую правку, ни адаптацию S03.
    if path.is_symlink():
        raise ValueError(f"Symlink вместо baseline файла: {path.relative_to(ROOT)}")
    if path.exists():
        if path.read_bytes() != content:
            raise ValueError(f"Baseline отличается: {path.relative_to(ROOT)}")
    elif extract:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
        path.chmod(int(mode, 8) & 0o777)
    else:
        raise ValueError(f"Отсутствует: {path.relative_to(ROOT)}")
    if path.stat().st_mode & 0o777 != int(mode, 8) & 0o777:
        raise ValueError(f"Режим файла отличается: {path.relative_to(ROOT)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--donor", type=Path, required=True)
    parser.add_argument("--extract", action="store_true", help="создать отсутствующие файлы")
    arguments = parser.parse_args()
    records = selected_blobs(arguments.donor)
    for record, content in blob_contents(arguments.donor, records):
        record["sha256"] = hashlib.sha256(content).hexdigest()
        record["size_bytes"] = len(content)
        store_or_check(ROOT / record["destination_path"], content,
                       record["git_mode"], arguments.extract)
    license_content = (ROOT / "docs/engine-preparation/licenses/cros-libva-LICENSE").read_bytes()
    license_hash = hashlib.sha256(license_content).hexdigest()
    if license_hash != "3abff8ddf961dfaf4b0cb5dc49a60da7f7c1f40db2c77a82c564349db91a8b04":
        raise ValueError("Восстановленная лицензия не совпадает с S01")
    recovered_path = "crates/cros-libva-patch/LICENSE"
    store_or_check(ROOT / recovered_path, license_content, "100644", arguments.extract)
    # Проверяем не только hashes, но и отсутствие лишних файлов в imported trees.
    expected = {r["destination_path"] for r in records} | {recovered_path}
    directories = {str(Path(*Path(r["destination_path"]).parts[:2]))
                   for r in records if r["destination_path"].startswith("crates/")}
    directories.add(REFERENCE)
    actual = {str(p.relative_to(ROOT)) for directory in directories
              for p in (ROOT / directory).rglob("*") if p.is_file() or p.is_symlink()}
    if actual != expected:
        raise ValueError(f"Лишние/пропущенные файлы: {sorted(actual ^ expected)}")
    provenance = {
        "schema_version": 1, "source_commit": COMMIT,
        "method": "git ls-tree + cat-file --batch; no working-tree reads",
        "first_party_crates": 24, "patch_crates": 7, "files": records,
        "supplements": [{"destination_path": recovered_path, "sha256": license_hash,
                        "size_bytes": len(license_content), "kind": "upstream-license-recovery",
                        "source_url": "https://raw.githubusercontent.com/chromeos/cros-libva/"
                        "ad2ec9f0a3b66d38310b93c5a25d4c415c022a04/LICENSE"}],
    }
    encoded = (json.dumps(provenance, indent=2, ensure_ascii=False) + "\n").encode()
    store_or_check(MANIFEST, encoded, "100644", arguments.extract)
    print(f"PASS: {len(records)} pristine blobs + 1 recovered LICENSE; exact bytes/modes/file set")


if __name__ == "__main__":
    main()
