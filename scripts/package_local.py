#!/usr/bin/env python3
"""Assemble the normal-named local Picasso Suite builds from already-built artifacts.

This never bumps the project version, tags, publishes, or asserts release readiness.
The caller supplies the tested build and its verification report. The previous package
is retained as a complete backup if it already exists.
"""
from __future__ import annotations

import argparse
import hashlib
import shutil
import tempfile
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"


def digest(path: Path) -> str:
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify_base(base: Path) -> None:
    if not base.is_dir() or any(p.is_symlink() or not (p.is_file() or p.is_dir()) for p in base.rglob("*")):
        raise ValueError(f"Not a regular package tree: {base}")
    expected: dict[str, str] = {}
    for line in (base / "SHA256SUMS").read_text().splitlines():
        value, name = line.split("  ", 1)
        location = Path(name)
        if location.is_absolute() or ".." in location.parts or name in expected:
            raise ValueError(f"Invalid package manifest entry: {name}")
        expected[name] = value
    actual = {p.relative_to(base).as_posix(): digest(p) for p in base.rglob("*")
              if p.is_file() and p.relative_to(base).as_posix() != "SHA256SUMS"}
    if expected != actual:
        raise ValueError(f"Package base failed manifest verification: {base}")


def check_no_bundled_ai(root: Path) -> None:
    """Guard the lightweight desktop/Web package boundary; optional runtime/model data is separate."""
    blocked_folders={"venv",".venv","local-ai-tools","huggingface"}
    blocked_suffixes={".onnx",".safetensors",".gguf",".ggml",".pt",".pth",".tflite"}
    for path in root.rglob("*"):
        rel=path.relative_to(root)
        if any(part.lower() in blocked_folders or part.lower().startswith("models--") for part in rel.parts) or (path.is_file() and (path.suffix.lower() in blocked_suffixes or path.name.lower() in {"model.bin","pytorch_model.bin","pyvenv.cfg",".env"})):
            raise ValueError(f"Optional AI runtime, model, or credential must not be bundled: {rel}")


def replace_file(source: Path, destination: Path) -> None:
    if not source.is_file() or source.is_symlink() or source.stat().st_size == 0:
        raise ValueError(f"Missing or invalid build file: {source}")
    shutil.copy2(source, destination)
    if digest(source) != digest(destination):
        raise ValueError(f"Copied build file differs: {source}")


def package(platform: str, base: Path, build: Path, report: Path) -> Path:
    verify_base(base)
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    normal = DIST / ("picasso-suite-linux-x86_64" if platform == "linux" else "picasso-suite-web")
    if normal.is_symlink() or (normal.exists() and not normal.is_dir()):
        raise ValueError(f"Unexpected normal package destination: {normal}")
    stage = Path(tempfile.mkdtemp(prefix=".picasso-package-", dir=DIST))
    backup = None
    try:
        shutil.copytree(base, stage, dirs_exist_ok=True)
        check_no_bundled_ai(stage)
        if platform == "linux":
            replace_file(build / "picasso-suite", stage / "picasso-suite-bin")
            replace_file(build / "picasso-bridge", stage / "picasso-bridge-bin")
            for name in ("picasso-suite", "picasso-bridge", "picasso-suite-bin", "picasso-bridge-bin"):
                if not (stage / name).stat().st_mode & 0o111:
                    raise ValueError(f"Not executable: {name}")
            replace_file(ROOT / "third_party" / "candle-core" / "LICENSE", stage / "CANDLE-LICENSE.txt")
            replace_file(ROOT / "third_party" / "candle-core" / "PICASSO-PATCH.md", stage / "CANDLE-PATCH.md")
            replace_file(ROOT / "docs" / "mcp.md", stage / "MCP.md")
            replace_file(ROOT / "docs" / "ai-workflows.md", stage / "AI-WORKFLOWS.md")
            replace_file(ROOT / "docs" / "advanced-local-workflows.md", stage / "ADVANCED-WORKFLOWS.md")
            info = "Run ./picasso-suite. Optional local AI editing: ./picasso-bridge mcp --workspace /absolute/existing/workspace.\n"
        else:
            for name in ("index.html", "picasso-suite.js", "picasso-suite_bg.wasm"):
                replace_file(build / name, stage / name)
            info = "Web build; native AI integration and desktop-only tools require Picasso Suite desktop.\n"
        replace_file(report, stage / "VERIFICATION.md")
        (stage / "README.txt").write_text(
            f"Picasso Suite — {'Linux x86_64' if platform == 'linux' else 'Web'}\n"
            f"Software version: {version}. Local build, not a published release.\n"
            + info + "See VERIFICATION.md for actual validation and limitations.\n", encoding="utf-8")
        (stage / "SHA256SUMS").write_text("".join(
            f"{digest(p)}  {p.relative_to(stage).as_posix()}\n"
            for p in sorted(stage.rglob("*")) if p.is_file() and p.relative_to(stage).as_posix() != "SHA256SUMS"
        ), encoding="utf-8")
        check_no_bundled_ai(stage)
        verify_base(stage)
        if normal.exists():
            # Never remove the previous build. Keep it alongside the normal build in history.
            history = DIST / "history"
            if history.is_symlink() or (history.exists() and not history.is_dir()):
                raise ValueError(f"Unexpected package history: {history}")
            history.mkdir(exist_ok=True)
            stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
            backup = history / f"{normal.name}-{stamp}"
            normal.rename(backup)
        try:
            stage.rename(normal)
        except OSError:
            if backup is not None:
                backup.rename(normal)
            raise
        return normal
    finally:
        if stage.exists():
            shutil.rmtree(stage)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("linux", "web"))
    parser.add_argument("--base", type=Path, required=True, help="Existing verified package with licenses/support files")
    parser.add_argument("--build", type=Path, required=True, help="Directory of freshly built native binaries or Web assets")
    parser.add_argument("--verification", type=Path, required=True, help="Actual validation report, not a release readiness claim")
    args = parser.parse_args()
    print(package(args.platform, args.base.resolve(), args.build.resolve(), args.verification.resolve()))


if __name__ == "__main__":
    main()
