#!/usr/bin/env python3
"""
Unified version bump, Developer-ID package build, GitHub Release & Cloudflare deploy CLI.

Usage:
  python3 scripts/release.py 2.0.1            # Update version across all files & SEO pages
  python3 scripts/release.py 2.0.1 --tag      # Also commit and create git tag v2.0.1
  python3 scripts/release.py 2.0.1 --push     # Commit, tag v2.0.1, and push branch + tag to origin
  python3 scripts/release.py 2.0.1 --publish  # Full release: bump -> build signed macOS+Win -> tag & push -> upload GitHub Release + deploy Cloudflare site
"""

import argparse
import hashlib
import os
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


def write_sha256sums(dist_dir: Path, files: list[str]) -> Path:
    lines = []
    for fname in files:
        fpath = dist_dir / fname
        digest = hashlib.sha256(fpath.read_bytes()).hexdigest()
        lines.append(f"{digest}  {fname}")
    out = dist_dir / "SHA256SUMS.txt"
    out.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return out


def resolve_gh_env() -> dict[str, str]:
    env = dict(os.environ)
    for k in ("HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "ALL_PROXY", "all_proxy"):
        env.pop(k, None)
    if not env.get("GH_TOKEN"):
        try:
            proc = subprocess.run(
                ["git", "credential-osxkeychain", "get"],
                input="protocol=https\nhost=github.com\n\n",
                text=True,
                capture_output=True,
                check=False,
            )
            for line in proc.stdout.splitlines():
                if line.startswith("password="):
                    env["GH_TOKEN"] = line.split("=", 1)[1].strip()
                    break
        except Exception:
            pass
    return env


def main() -> None:
    parser = argparse.ArgumentParser(description="Bump OneGlass version and publish release.")
    parser.add_argument("version", help="Target semantic version (e.g. 2.0.1)")
    parser.add_argument("--tag", action="store_true", help="Create git commit and annotated tag vX.Y.Z")
    parser.add_argument("--push", action="store_true", help="Commit, tag vX.Y.Z, and push branch + tag to origin")
    parser.add_argument(
        "--publish",
        action="store_true",
        help="Build signed macOS & Windows packages, push tag, and upload GitHub Release assets (website /downloads/* auto-syncs via Cloudflare Worker)",
    )
    parser.add_argument(
        "--deploy-web",
        action="store_true",
        help="Also redeploy static HTML/SEO pages to Cloudflare",
    )
    args = parser.parse_args()

    ver = args.version.lstrip("v").strip()
    if not SEMVER_RE.match(ver):
        print(f"[release] Invalid semantic version '{args.version}' (expected X.Y.Z)", file=sys.stderr)
        sys.exit(1)

    (ROOT / "VERSION").write_text(ver + "\n", encoding="utf-8")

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

    subprocess.check_call([sys.executable, str(ROOT / "scripts" / "build_seo_pages.py")], cwd=ROOT)
    print(f"[release] Updated OneGlass version to {ver}")

    if args.publish:
        pkg_env = dict(os.environ)
        pkg_env["SKIP_INSTALL"] = "1"
        subprocess.check_call(["bash", str(ROOT / "scripts" / "package_v2.sh")], cwd=ROOT, env=pkg_env)

    if args.tag or args.push or args.publish:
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
        subprocess.check_call(["git", "tag", "-f", "-a", tag_name, "-m", f"OneGlass {tag_name}"], cwd=ROOT)
        print(f"[release] Tagged {tag_name}")

        if args.push or args.publish:
            subprocess.check_call(["git", "push", "origin", "HEAD"], cwd=ROOT)
            subprocess.check_call(["git", "push", "-f", "origin", tag_name], cwd=ROOT)
            print(f"[release] Pushed branch and tag {tag_name} to origin")

        if args.publish:
            dist_dir = ROOT / "dist"
            asset_names = ["OneGlass-macOS-arm64.zip", "OneGlass-Windows-x64.zip", "OneGlass.exe"]
            sums_path = write_sha256sums(dist_dir, asset_names)
            upload_paths = [str(dist_dir / n) for n in asset_names] + [str(sums_path)]

            gh_env = resolve_gh_env()
            view = subprocess.run(["gh", "release", "view", tag_name], cwd=ROOT, env=gh_env, capture_output=True)
            if view.returncode == 0:
                subprocess.check_call(["gh", "release", "upload", tag_name, "--clobber", *upload_paths], cwd=ROOT, env=gh_env)
            else:
                subprocess.check_call(
                    [
                        "gh",
                        "release",
                        "create",
                        tag_name,
                        "--title",
                        f"OneGlass {tag_name}",
                        "--generate-notes",
                        *upload_paths,
                    ],
                    cwd=ROOT,
                    env=gh_env,
                )
            print(f"[release] Published signed assets to GitHub Release {tag_name} (oneglass.name666.top/downloads/* auto-proxies releases/latest)")
            if args.deploy_web:
                subprocess.check_call(["bash", str(ROOT / "scripts" / "deploy_web.sh")], cwd=ROOT)
                print("[release] Synced static HTML/SEO pages to https://oneglass.name666.top")


if __name__ == "__main__":
    main()
