#!/usr/bin/env bash
set -euo pipefail

if ! command -v codex >/dev/null 2>&1; then
  echo "ERROR: 'codex' CLI not found in PATH." >&2
  exit 1
fi

codex --version
codex plugin marketplace add openai/plugins --ref main || true
codex plugin marketplace add . || true
codex plugin marketplace list
codex plugin list --json || true
