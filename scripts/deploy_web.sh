#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

DOMAIN="${1:-https://oneglass.name666.top}"

python3 scripts/build_seo_pages.py --domain "$DOMAIN"

rm -rf dist/cf-pages
mkdir -p dist/cf-pages
rsync -a --exclude 'downloads' website/ dist/cf-pages/

CI=true npx --prefer-offline -y wrangler deploy
