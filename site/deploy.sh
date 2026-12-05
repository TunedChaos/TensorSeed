#!/usr/bin/env bash
# Deploy the Tensorseed Pages sites.
#
# Usage:
#   site/deploy.sh
#     Deploy tensorseed.dev and explore.tensorseed.dev. Skips the official
#     catalog at catalog.tensorseed.dev, which the weekly re-sign publishes.
#   site/deploy.sh --with-catalog
#     Also deploy the catalog, but only after a freshness check against the
#     live head. The check runs before any Pages upload. It refuses if the
#     local site/catalog/tensorseed/head.json is expired, if its expiry is
#     older than the live head, or if its revision is lower.
#   site/deploy.sh --with-catalog --force-catalog
#     Deploy the catalog even if the freshness check fails. Prints a loud
#     warning. --force-catalog is an error without --with-catalog.
#   site/deploy.sh --dry-run
#     Run the same checks and print what would be deployed, without
#     building or uploading.
#
# Prerequisites, checked before anything is built or uploaded: pnpm,
# python3, cargo, rustup with the wasm32-unknown-unknown target, and
# wasm-bindgen-cli at exactly the wasm-bindgen version in Cargo.lock (the
# explorer's bindings are generated with it).
#
# Required environment (not needed for --dry-run):
#   CLOUDFLARE_API_TOKEN    Account Cloudflare Pages Edit, and Zone DNS Edit
#                           for tensorseed.dev when attaching custom domains.
#   CLOUDFLARE_ACCOUNT_ID   the Cloudflare account that owns the Pages projects.
#
# This script never prints the token. It only checks that the variable is set.
#
# Pages projects:
#   tensorseed          site/build            -> tensorseed.dev
#                                               tensorseed.pages.dev
#                       (the SvelteKit site in site/, prerendered, plus
#                       copies of site/catalog and site/mirror)
#   tensorseed-catalog  site/catalog          -> catalog.tensorseed.dev
#                                               tensorseed-catalog.pages.dev
#                       (not deployed by default)
#   tensorseed-explorer explorer/dist         -> explore.tensorseed.dev
#                                               tensorseed-explorer.pages.dev
#
# The catalog project serves the SPEC 6.8 tree at the origin of
# catalog.tensorseed.dev (file.base_url), rather than under a /catalog path.
# Custom domains are attached once with the Pages domains API (see below).
set -euo pipefail

usage() {
  sed -n '2,25p' "$0" | sed 's/^# \?//'
}

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# Outside a Node project wrangler may resolve its cache to /node_modules/.cache
# and fail with EACCES after uploading; keep the cache somewhere writable.
export WRANGLER_CACHE_DIR="${WRANGLER_CACHE_DIR:-${TMPDIR:-/tmp}/wrangler-cache}"

LIVE_HEAD_URL="${CATALOG_LIVE_URL:-https://catalog.tensorseed.dev/tensorseed/head.json}"
LOCAL_HEAD="${CATALOG_HEAD:-${ROOT}/site/catalog/tensorseed/head.json}"

DEPLOY_CATALOG=0
FORCE_CATALOG=0
DRY_RUN=0

for arg in "$@"; do
  case "$arg" in
    --with-catalog) DEPLOY_CATALOG=1 ;;
    --force-catalog) FORCE_CATALOG=1 ;;
    --dry-run) DRY_RUN=1 ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "unknown option: $arg" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ "${FORCE_CATALOG}" -eq 1 ] && [ "${DEPLOY_CATALOG}" -eq 0 ]; then
  echo "error: --force-catalog requires --with-catalog. The default deploy skips the official catalog." >&2
  exit 2
fi

# wrangler's dependencies esbuild and workerd fetch their platform binaries
# in install scripts, which pnpm 10 and later do not run unless allowed.
# Allow exactly those two, and nothing else.
WRANGLER=(pnpm dlx --allow-build=esbuild --allow-build=workerd wrangler)

# The wasm-bindgen version in Cargo.lock. The CLI that generates the
# explorer's bindings must be this exact version.
locked_wasm_bindgen() {
  awk '/^name = "wasm-bindgen"$/ { getline; gsub(/[^0-9.]/, ""); print; exit }' "${ROOT}/Cargo.lock"
}

# Check every tool the build needs before anything is built or uploaded, so
# a missing tool cannot leave one site deployed and the next one not.
check_prerequisites() {
  local ok=1 want have tool
  for tool in pnpm python3 cargo rustup; do
    if ! command -v "${tool}" >/dev/null 2>&1; then
      echo "error: ${tool} is not on PATH" >&2
      ok=0
    fi
  done
  if command -v rustup >/dev/null 2>&1 \
    && ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then
    echo "error: the wasm32-unknown-unknown Rust target is not installed. Run: rustup target add wasm32-unknown-unknown" >&2
    ok=0
  fi
  want="$(locked_wasm_bindgen)"
  if [ -z "${want}" ]; then
    echo "error: no wasm-bindgen version found in Cargo.lock" >&2
    ok=0
  elif ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "error: wasm-bindgen is not on PATH. The explorer needs wasm-bindgen-cli ${want}, the version in Cargo.lock. Install it with:" >&2
    echo "  cargo install wasm-bindgen-cli --locked --version ${want}" >&2
    ok=0
  else
    have="$(wasm-bindgen --version | awk '{print $2}')"
    if [ "${have}" != "${want}" ]; then
      echo "error: wasm-bindgen on PATH is ${have}, but Cargo.lock has ${want}; the bindings would not match. Install the right one with:" >&2
      echo "  cargo install wasm-bindgen-cli --locked --version ${want}" >&2
      ok=0
    fi
  fi
  [ "${ok}" -eq 1 ]
}

echo "Checking build prerequisites"
if ! check_prerequisites; then
  echo "Nothing was built or deployed." >&2
  exit 1
fi

# Compare the local signed catalog head to the live one. Prints LOCAL_* and
# LIVE_* on stdout. Exits 0 if the local head may be published, 1 if it
# must be refused, 3 if the live head could not be fetched.
check_catalog_freshness() {
  python3 - "$LOCAL_HEAD" "$LIVE_HEAD_URL" <<'PY'
import json, sys, urllib.error, urllib.request
from datetime import datetime, timezone

local_path, live_url = sys.argv[1], sys.argv[2]
now = int(datetime.now(timezone.utc).timestamp())

def die(msg, code=1):
    print(msg, file=sys.stderr)
    sys.exit(code)

def load_local(path):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except FileNotFoundError:
        die(f"local catalog head is missing: {path}")
    except (OSError, json.JSONDecodeError) as e:
        die(f"local catalog head could not be read: {path}: {e}")

def load_live(url):
    req = urllib.request.Request(url, headers={"User-Agent": "TensorseedDeploy/1"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.load(r)
    except (urllib.error.URLError, urllib.error.HTTPError, TimeoutError, json.JSONDecodeError) as e:
        die(f"could not fetch the live catalog head at {url}: {e}", 3)

def fields(doc, label):
    try:
        revision = int(doc["revision"])
        expires = int(doc["expires_unix"])
    except (KeyError, TypeError, ValueError) as e:
        die(f"{label} catalog head is missing a valid revision or expires_unix: {e}")
    return revision, expires

def fmt(ts):
    return datetime.fromtimestamp(ts, tz=timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")

local = load_local(local_path)
live = load_live(live_url)
local_rev, local_exp = fields(local, "local")
live_rev, live_exp = fields(live, "live")
print(f"LOCAL_REV={local_rev}")
print(f"LOCAL_EXP={local_exp}")
print(f"LOCAL_EXP_UTC={fmt(local_exp)}")
print(f"LIVE_REV={live_rev}")
print(f"LIVE_EXP={live_exp}")
print(f"LIVE_EXP_UTC={fmt(live_exp)}")

reasons = []
if local_exp <= now:
    reasons.append(f"the local head is expired ({fmt(local_exp)})")
if local_exp < live_exp:
    reasons.append(f"the local expiry ({fmt(local_exp)}) is older than the live expiry ({fmt(live_exp)})")
if local_rev < live_rev:
    reasons.append(f"the local revision ({local_rev}) is lower than the live revision ({live_rev})")
if reasons:
    print("catalog freshness check refused:", file=sys.stderr)
    for r in reasons:
        print(f"  - {r}", file=sys.stderr)
    sys.exit(1)
print("catalog freshness check passed", file=sys.stderr)
sys.exit(0)
PY
}

warn_force_catalog() {
  local reason="$1"
  cat <<EOF >&2

!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!
WARNING: --force-catalog is skipping the catalog freshness
guard. This can replace the live official catalog with an
older or expired head.

${reason}

Continuing only because --force-catalog was set.
!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!

EOF
}

if [ "${DEPLOY_CATALOG}" -eq 1 ]; then
  echo "Checking local catalog head against the live head (before any upload)"
  guard_err="$(mktemp)"
  trap 'rm -f "${guard_err}"' RETURN
  set +e
  GUARD_OUT="$(check_catalog_freshness 2> "${guard_err}")"
  GUARD_RC=$?
  set -e
  cat "${guard_err}" >&2 || true
  if [ -n "${GUARD_OUT}" ]; then
    echo "${GUARD_OUT}"
  fi
  if [ "${GUARD_RC}" -eq 0 ]; then
    echo "Local catalog head is fresh enough to publish."
  elif [ "${FORCE_CATALOG}" -eq 1 ]; then
    warn_force_catalog "$(cat "${guard_err}")"
  else
    echo "Refusing to deploy tensorseed-catalog. Fix the local head, or pass --with-catalog --force-catalog to override (this can publish an expired or older catalog)." >&2
    exit 1
  fi
fi

pages_deploy() {
  local dir="$1"
  local project="$2"
  if [ "${DRY_RUN}" -eq 1 ]; then
    echo "dry-run: would deploy ${dir} to ${project}"
    return 0
  fi
  "${WRANGLER[@]}" pages deploy "${dir}" --project-name "${project}" --branch main
}

if [ "${DRY_RUN}" -eq 1 ]; then
  echo "dry-run: no builds or Pages uploads"
  echo "dry-run: would deploy site/build to tensorseed"
  echo "dry-run: would deploy explorer/dist to tensorseed-explorer"
  if [ "${DEPLOY_CATALOG}" -eq 1 ]; then
    echo "dry-run: would deploy site/catalog to tensorseed-catalog"
  else
    echo "dry-run: skipping tensorseed-catalog (pass --with-catalog to deploy it)"
  fi
  exit 0
fi

for v in CLOUDFLARE_API_TOKEN CLOUDFLARE_ACCOUNT_ID; do
  if [ -z "${!v:-}" ]; then
    echo "$v is not set" >&2
    exit 1
  fi
done
echo "CLOUDFLARE_API_TOKEN is set (length ${#CLOUDFLARE_API_TOKEN})"
echo "CLOUDFLARE_ACCOUNT_ID is set (length ${#CLOUDFLARE_ACCOUNT_ID})"

cd "${ROOT}"

echo "Generating the XCH support QR"
QR_VENV="${WRANGLER_CACHE_DIR}/qr-venv"
if ! python3 -c "import segno" >/dev/null 2>&1; then
  if [ ! -x "${QR_VENV}/bin/python" ]; then
    python3 -m venv "${QR_VENV}"
    "${QR_VENV}/bin/pip" install -q segno
  fi
  "${QR_VENV}/bin/python" "${ROOT}/scripts/generate-xch-qr.py"
else
  python3 "${ROOT}/scripts/generate-xch-qr.py"
fi

echo "Building the tensorseed site into site/build"
(cd site && pnpm install --frozen-lockfile && pnpm check && pnpm build)
# site/scripts/assemble.mjs (run by pnpm build) checks that every route,
# 404.html, the catalog copy, and the XCH address from
# site/xch-donate-address.txt are in site/build.

echo "Deploying tensorseed from site/build"
pages_deploy site/build tensorseed

if [ "${DEPLOY_CATALOG}" -eq 1 ]; then
  echo "Deploying tensorseed-catalog from site/catalog"
  pages_deploy site/catalog tensorseed-catalog
else
  echo "Skipping tensorseed-catalog (the official catalog is published by the weekly re-sign; pass --with-catalog to deploy it)"
fi

echo "Building and deploying tensorseed-explorer from explorer/dist"
(cd explorer && pnpm install --frozen-lockfile && pnpm build)
pages_deploy explorer/dist tensorseed-explorer

cat <<'EOF'

If you still need to attach the custom domains (once per project):

  curl -sS -X POST \
    "https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID}/pages/projects/tensorseed/domains" \
    -H "Authorization: Bearer ${CLOUDFLARE_API_TOKEN}" \
    -H "Content-Type: application/json" \
    -d '{"name":"tensorseed.dev"}'

  curl -sS -X POST \
    "https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID}/pages/projects/tensorseed-catalog/domains" \
    -H "Authorization: Bearer ${CLOUDFLARE_API_TOKEN}" \
    -H "Content-Type: application/json" \
    -d '{"name":"catalog.tensorseed.dev"}'

  curl -sS -X POST \
    "https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID}/pages/projects/tensorseed-explorer/domains" \
    -H "Authorization: Bearer ${CLOUDFLARE_API_TOKEN}" \
    -H "Content-Type: application/json" \
    -d '{"name":"explore.tensorseed.dev"}'

If Cloudflare does not create the DNS records, add proxied CNAMEs:

  tensorseed.dev          CNAME  tensorseed.pages.dev
  catalog.tensorseed.dev  CNAME  tensorseed-catalog.pages.dev
  explore.tensorseed.dev  CNAME  tensorseed-explorer.pages.dev

Create the projects first, if they do not exist:

  pnpm dlx --allow-build=esbuild --allow-build=workerd wrangler pages project create tensorseed --production-branch main
  pnpm dlx --allow-build=esbuild --allow-build=workerd wrangler pages project create tensorseed-catalog --production-branch main
  pnpm dlx --allow-build=esbuild --allow-build=workerd wrangler pages project create tensorseed-explorer --production-branch main

EOF
