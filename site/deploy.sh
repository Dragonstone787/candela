#!/bin/sh
# Builds the website and puts it online at candelapc.com (site/wrangler.jsonc). The token comes in CLOUDFLARE_API_TOKEN.
# --dry-run builds and checks everything but uploads nothing.
# The upload tool is wrangler at the version in site/package.json, as site/package-lock.json fixes it with everything it
# depends on, installed without running its packages' install scripts. The token reaches only the two uploads.
set -eu
cd "$(dirname "$0")/.."
token=${CLOUDFLARE_API_TOKEN:-}
unset CLOUDFLARE_API_TOKEN
[ -n "$token" ] || [ "${1:-}" = --dry-run ] || { echo "CLOUDFLARE_API_TOKEN isn't set" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "there are changes that aren't committed" >&2; exit 1; }
[ -f site/package-lock.json ] || { echo "site/package-lock.json is missing: run once 'npm install --prefix site --package-lock-only --ignore-scripts' and commit it" >&2; exit 1; }
node site/build.mjs dist/online
npm ci --prefix site --ignore-scripts --no-audit --no-fund
export WRANGLER_SEND_METRICS=false
CLOUDFLARE_API_TOKEN=$token site/node_modules/.bin/wrangler deploy --config site/wrangler.jsonc "$@"
CLOUDFLARE_API_TOKEN=$token site/node_modules/.bin/wrangler deploy --config site/www/wrangler.jsonc "$@"
