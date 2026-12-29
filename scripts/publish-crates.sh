#!/usr/bin/env bash
# Publishes the Scion Framework workspace crates to crates.io in strict topological order.
#
# Usage:
#   bash scripts/publish-crates.sh                    # publish all 17 crates in order
#   bash scripts/publish-crates.sh --from scion-ui    # resume from a specific crate
#   bash scripts/publish-crates.sh --dry-run          # workspace dry-run verification only
#   bash scripts/publish-crates.sh --no-wait-429      # exit with resume command on HTTP 429
#
# Authentication:
#   Run `cargo login` beforehand (or export CARGO_REGISTRY_TOKEN in your shell).
#   This script never reads, stores, or echoes any crates.io API token.

set -euo pipefail

# Strict topological dependency order (verified cycle-free across normal + dev deps).
CRATES=(
  "scion-core"
  "scion-codesign"
  "scion-ios-deploy"
  "scion-net"
  "scion-ai"
  "scion-layout"
  "scion-platform"
  "scion-router"
  "scion-plugin"
  "scion-wasm-abi"
  "scion-ota"
  "scion-android"
  "scion-ios"
  "scion-ui"
  "scion-framework"
  "scion-web"
  "scion-cli"
)

FROM_CRATE=""
DRY_RUN=0
ALLOW_DIRTY=0
PROPAGATION_SLEEP=20
RATE_LIMIT_SLEEP=610
WAIT_ON_429=1
EXTRA_ARGS=()

usage() {
  cat <<'EOF'
Usage: bash scripts/publish-crates.sh [OPTIONS]

Options:
  --from <crate>            Resume publishing starting at <crate>
  --dry-run                 Verify packaging and dependency resolution without uploading
  --sleep <seconds>         Wait after each published crate for index propagation (default: 20)
  --rate-limit-wait <secs>  Wait duration after HTTP 429 before retrying (default: 610)
  --no-wait-429             Do not sleep on HTTP 429; print the --from resume command and exit 75
  --allow-dirty             Pass --allow-dirty to cargo publish
  -h, --help                Show this help text
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --from)
      [[ $# -ge 2 ]] || { echo "error: --from requires a crate name" >&2; exit 2; }
      FROM_CRATE="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --sleep)
      [[ $# -ge 2 ]] || { echo "error: --sleep requires seconds" >&2; exit 2; }
      PROPAGATION_SLEEP="$2"
      shift 2
      ;;
    --rate-limit-wait)
      [[ $# -ge 2 ]] || { echo "error: --rate-limit-wait requires seconds" >&2; exit 2; }
      RATE_LIMIT_SLEEP="$2"
      shift 2
      ;;
    --no-wait-429)
      WAIT_ON_429=0
      shift
      ;;
    --allow-dirty)
      ALLOW_DIRTY=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

# Always execute from the repository root.
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# Resolve stock upstream cargo (prefer rustup's toolchain cargo over custom wrappers in PATH).
resolve_stock_cargo() {
  if [[ -n "${CARGO_BIN:-}" ]]; then
    echo "$CARGO_BIN"
    return
  fi
  if command -v rustup >/dev/null 2>&1; then
    local rustup_cargo
    if rustup_cargo="$(rustup which cargo 2>/dev/null)" && [[ -x "$rustup_cargo" ]]; then
      echo "$rustup_cargo"
      return
    fi
  fi
  command -v cargo
}

CARGO_CMD="$(resolve_stock_cargo)"
if [[ -z "$CARGO_CMD" || ! -x "$CARGO_CMD" ]]; then
  echo "error: could not locate stock cargo binary" >&2
  exit 1
fi

# Pair stock cargo with its matching rustc and isolate verification artifacts so
# publish verification never collides with artifacts built by another toolchain.
if [[ -z "${RUSTC:-}" ]] && command -v rustup >/dev/null 2>&1; then
  if rustup_rustc="$(rustup which rustc 2>/dev/null)" && [[ -x "$rustup_rustc" ]]; then
    export RUSTC="$rustup_rustc"
  fi
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target/publish-verify}"

echo "==> Using cargo: $CARGO_CMD ($("$CARGO_CMD" --version))"
if [[ -n "${RUSTC:-}" ]]; then
  echo "==> Using rustc: $RUSTC ($("$RUSTC" --version))"
fi
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

if [[ "$ALLOW_DIRTY" -eq 1 ]]; then
  EXTRA_ARGS+=("--allow-dirty")
fi

# Validate --from if provided.
START_INDEX=0
if [[ -n "$FROM_CRATE" ]]; then
  FOUND=0
  for i in "${!CRATES[@]}"; do
    if [[ "${CRATES[$i]}" == "$FROM_CRATE" ]]; then
      START_INDEX="$i"
      FOUND=1
      break
    fi
  done
  if [[ "$FOUND" -ne 1 ]]; then
    echo "error: unknown crate '$FROM_CRATE' for --from" >&2
    echo "valid crates: ${CRATES[*]}" >&2
    exit 2
  fi
fi

# Dry-run uses workspace-wide verification so unpublished sibling crates resolve locally.
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "==> Running workspace-wide dry-run verification across all ${#CRATES[@]} crates..."
  "$CARGO_CMD" publish --workspace --dry-run "${EXTRA_ARGS[@]}"
  echo "==> Dry-run passed for all ${#CRATES[@]} crates."
  exit 0
fi

TOTAL="${#CRATES[@]}"
TMP_LOG="$(mktemp "${TMPDIR:-/tmp}/scion-publish.XXXXXX.log")"
# The index `scion api` answers from: the packaged CLI has no sibling sources to read it out of.
API_INDEX="crates/scion-cli/bundled/api-index.txt"
trap 'rm -f "$TMP_LOG" "$API_INDEX"' EXIT

publish_one() {
  local crate="$1"
  local idx="$2"
  local crate_args=("${EXTRA_ARGS[@]+"${EXTRA_ARGS[@]}"}")
  if [[ "$crate" == "scion-cli" ]]; then
    # Checked here because cargo's own check is turned off below.
    if [[ "$ALLOW_DIRTY" -ne 1 && -n "$(git status --porcelain -- crates/scion-cli ai)" ]]; then
      echo "error: crates/scion-cli has uncommitted changes; commit them or pass --allow-dirty" >&2
      return 1
    fi
    "$CARGO_CMD" run --quiet -p scion-cli --bin scion -- api dump > "$API_INDEX"
    # The index is generated, so the tree is dirty by exactly that file.
    [[ "$ALLOW_DIRTY" -eq 1 ]] || crate_args+=("--allow-dirty")
  fi

  while true; do
    echo ""
    echo "==> [$((idx + 1))/${TOTAL}] Publishing ${crate}..."
    : > "$TMP_LOG"

    set +e
    "$CARGO_CMD" publish -p "$crate" "${crate_args[@]+"${crate_args[@]}"}" 2>&1 | tee "$TMP_LOG"
    local status="${PIPESTATUS[0]}"
    set -e

    if [[ "$status" -eq 0 ]]; then
      echo "==> Published ${crate} cleanly."
      return 0
    fi

    # Already uploaded at this version: treat as idempotent and move on.
    if grep -Eqi "crate version .* is already uploaded|already exists on crates\.io" "$TMP_LOG"; then
      echo "==> Skipping ${crate}: this version is already uploaded on crates.io."
      return 0
    fi

    # crates.io new-crate burst limit (HTTP 429 Too Many Requests).
    if grep -Eqi "status 429|Too Many Requests|Please try again after" "$TMP_LOG"; then
      local retry_hint
      retry_hint="$(grep -Ei "Please try again after" "$TMP_LOG" | tail -n 1 || true)"
      echo ""
      echo "!! Hit crates.io HTTP 429 rate limit while publishing '${crate}'." >&2
      if [[ -n "$retry_hint" ]]; then
        echo "!! Server hint: ${retry_hint}" >&2
      fi
      echo "!! Resume anytime with: bash scripts/publish-crates.sh --from ${crate}" >&2

      if [[ "$WAIT_ON_429" -eq 0 ]]; then
        exit 75
      fi

      echo "==> Sleeping ${RATE_LIMIT_SLEEP}s for crates.io cooldown before retrying ${crate}..."
      sleep "$RATE_LIMIT_SLEEP"
      continue
    fi

    echo "!! Publishing '${crate}' failed (exit ${status})." >&2
    echo "!! Fix the issue and resume with: bash scripts/publish-crates.sh --from ${crate}" >&2
    exit "$status"
  done
}

for ((i = START_INDEX; i < TOTAL; i++)); do
  crate="${CRATES[$i]}"
  publish_one "$crate" "$i"

  if (( i + 1 < TOTAL )); then
    echo "==> Waiting ${PROPAGATION_SLEEP}s for crates.io index propagation..."
    sleep "$PROPAGATION_SLEEP"
  fi
done

echo ""
echo "==> All ${TOTAL} Scion Framework crates published cleanly."
