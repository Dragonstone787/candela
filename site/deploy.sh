#!/bin/sh
# Builds the website and puts it online at candelapc.com (site/wrangler.jsonc). The token comes in CLOUDFLARE_API_TOKEN.
# --dry-run builds and checks everything but uploads nothing.
set -eu
cd "$(dirname "$0")/.."
[ -n "${CLOUDFLARE_API_TOKEN:-}" ] || [ "${1:-}" = --dry-run ] || { echo "CLOUDFLARE_API_TOKEN isn't set" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "there are changes that aren't committed" >&2; exit 1; }
node site/build.mjs dist/online
export WRANGLER_SEND_METRICS=false
npx --yes wrangler@4 deploy --config site/wrangler.jsonc "$@"
npx --yes wrangler@4 deploy --config site/www/wrangler.jsonc "$@"
