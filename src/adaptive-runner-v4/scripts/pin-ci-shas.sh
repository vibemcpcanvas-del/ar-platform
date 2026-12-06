#!/usr/bin/env bash
set -euo pipefail

# One-shot helper to pin exact 40-char commit SHAs in .github/workflows/*.yml
# and immutable @sha256 digest in .clusterfuzzlite/Dockerfile using `gh` and `docker`.

CFLITE_SHA="$(gh api repos/google/clusterfuzzlite/commits/v1 --jq .sha)"
ATTEST_SHA="$(gh api repos/actions/attest-build-provenance/commits/v2 --jq .sha)"
SCORECARD_SHA="$(gh api repos/ossf/scorecard-action/commits/v2.4.1 --jq .sha)"

sed -i.bak -E "s|google/clusterfuzzlite/actions/(build_fuzzers|run_fuzzers)@[0-9a-f]{40}|google/clusterfuzzlite/actions/\1@${CFLITE_SHA}|g" .github/workflows/cflite.yml
sed -i.bak -E "s|actions/attest-build-provenance@[0-9a-f]{40}|actions/attest-build-provenance@${ATTEST_SHA}|g" .github/workflows/release.yml
sed -i.bak -E "s|ossf/scorecard-action@[0-9a-f]{40}|ossf/scorecard-action@${SCORECARD_SHA}|g" .github/workflows/scorecard.yml
rm -f .github/workflows/*.bak

if command -v docker >/dev/null 2>&1; then
  BUILDER_DIGEST="$(docker buildx imagetools inspect gcr.io/oss-fuzz-base/base-builder-rust:latest --format '{{json .Manifest.Digest}}' | tr -d '"')"
  if [[ -n "${BUILDER_DIGEST}" ]]; then
    sed -i.bak -E "s|gcr.io/oss-fuzz-base/base-builder-rust@sha256:[0-9a-f]{64}|gcr.io/oss-fuzz-base/base-builder-rust@${BUILDER_DIGEST}|g" .clusterfuzzlite/Dockerfile
    rm -f .clusterfuzzlite/Dockerfile.bak
  fi
fi

echo "Pinned SHAs successfully:"
echo "  clusterfuzzlite: ${CFLITE_SHA}"
echo "  attest-build-provenance: ${ATTEST_SHA}"
echo "  scorecard-action: ${SCORECARD_SHA}"
