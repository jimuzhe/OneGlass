#!/usr/bin/env python3
"""
Unified version bump & release tag helper for OneGlass.

Usage:
  python3 scripts/release.py 2.0.1          # Update version across all files & SEO pages
  python3 scripts/release.py 2.0.1 --tag    # Also commit and create git tag v2.0.1
  python3 scripts/release.py 2.0.1 --push   # Commit, tag v2.0.1, and push to origin (triggers GitHub Release CI/CD)
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEMVER_RE = re.compile(r"^\d+\.\d+\.\d+$")


def replace_once(path: Path, pattern: str, repl: str) -> None:
    txt = path.read_text(encoding="utf-8")
    new_txt, n = re.subn(pattern, repl, txt, count=1, flags=re.MULTILINE)
    if n == 0 and repl not in txt:
        raise RuntimeError(f"Pattern not matched in {path.relative_to(ROOT)}: {pattern}")
    path.write_text(new_txt, encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description="Bump OneGlass version and optionally tag/push release.")
    parser.add_argument("version", help="Target semantic version (e.g. 2.0.1)")
    parser.add_argument("--tag", action="store_true", help="Create git commit and annotated tag vX.Y.Z")
    parser.add_argument("--push", action="store_true", help="Commit, tag vX.Y.Z, and push branch + tag to origin")
    args = parser.parse_args()

    ver = args.version.lstrip("v").strip()
    if not SEMVER_RE.match(ver):
        print(f"[release] Invalid semantic version '{args.version}' (expected X.Y.Z)", file=sys.stderr)
        sys.exit(1)

    # 1. Root VERSION file
    (ROOT / "VERSION").write_text(ver + "\n", encoding="utf-8")

    # 2. Windows Cargo.toml & Cargo.lock
    replace_once(
        ROOT / "windows" / "Cargo.toml",
        r'^version\s*=\s*"[0-9]+\.[0-9]+\.[0-9]+"',
        f'version = "{ver}"',
    )
    cargo_lock = ROOT / "windows" / "Cargo.lock"
    if cargo_lock.exists():
        replace_once(
            cargo_lock,
            r'(name\s*=\s*"oneglass"\nversion\s*=\s*")[0-9]+\.[0-9]+\.[0-9]+(")',
            rf"\g<1>{ver}\2",
        )

    # 3. Fallback UI version labels in macOS & Windows
    replace_once(
        ROOT / "macos" / "Sources" / "SettingsAndOnboardingViews.swift",
        r'(\?\?\s*")[0-9]+\.[0-9]+\.[0-9]+(")',
        rf"\g<1>{ver}\2",
    )
    replace_once(
        ROOT / "windows" / "ui" / "index.html",
        r'(<span id="aboutVersionValue">)[0-9]+\.[0-9]+\.[0-9]+(</span>)',
        rf"\g<1>{ver}\2",
    )
    replace_once(
        ROOT / "windows" / "ui" / "app_win.js",
        r"(s\.version\s*\|\|\s*')[0-9]+\.[0-9]+\.[0-9]+(')",
        rf"\g<1>{ver}\2",
    )

    # 4. Rebuild static SEO pages so JSON-LD softwareVersion stays in sync
    subprocess.check_call([sys.executable, str(ROOT / "scripts" / "build_seo_pages.py")], cwd=ROOT)
    print(f"[release] Updated OneGlass version to {ver}")

    if args.tag or args.push:
        tag_name = f"v{ver}"
        subprocess.check_call(
            [
                "git",
                "add",
                "VERSION",
                "windows/Cargo.toml",
                "windows/Cargo.lock",
                "macos/Sources/SettingsAndOnboardingViews.swift",
                "windows/ui/index.html",
                "windows/ui/app_win.js",
                "website/",
            ],
            cwd=ROOT,
        )
        status = subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True).strip()
        if status:
            subprocess.check_call(["git", "commit", "-m", f"chore(release): {tag_name}"], cwd=ROOT)
        subprocess.check_call(["git", "tag", "-a", tag_name, "-m", f"OneGlass {tag_name}"], cwd=ROOT)
        print(f"[release] Created tag {tag_name}")

        if args.push:
            subprocess.check_call(["git", "push", "origin", "HEAD"], cwd=ROOT)
            subprocess.check_call(["git", "push", "origin", tag_name], cwd=ROOT)
            print(f"[release] Pushed branch and tag {tag_name} to origin — GitHub Actions Release started!")


if __name__ == "__main__":
    main()
