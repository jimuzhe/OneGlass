#!/usr/bin/env python3
"""
Download official Microsoft.Web.WebView2 NuGet package and extract
x64 WebView2LoaderStatic.lib into windows/lib/WebView2LoaderStatic.lib if missing.
"""

import io
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT_LIB = ROOT / "windows" / "lib" / "WebView2LoaderStatic.lib"
NUGET_URL = "https://www.nuget.org/api/v2/package/Microsoft.Web.WebView2"
MEMBER_PATH = "build/native/x64/WebView2LoaderStatic.lib"


def main() -> None:
    if OUT_LIB.exists() and OUT_LIB.stat().st_size > 100_000:
        print(f"[fetch_webview2_lib] Cached {OUT_LIB.relative_to(ROOT)} ({OUT_LIB.stat().st_size} bytes)")
        return

    OUT_LIB.parent.mkdir(parents=True, exist_ok=True)
    print(f"[fetch_webview2_lib] Fetching {NUGET_URL} ...")
    req = urllib.request.Request(NUGET_URL, headers={"User-Agent": "OneGlass-Build/2.0"})
    with urllib.request.urlopen(req, timeout=60) as resp:
        nupkg_bytes = resp.read()

    with zipfile.ZipFile(io.BytesIO(nupkg_bytes)) as zf:
        if MEMBER_PATH not in zf.namelist():
            raise RuntimeError(f"{MEMBER_PATH} not found in Microsoft.Web.WebView2 package")
        OUT_LIB.write_bytes(zf.read(MEMBER_PATH))

    print(f"[fetch_webview2_lib] Extracted {OUT_LIB.relative_to(ROOT)} ({OUT_LIB.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
