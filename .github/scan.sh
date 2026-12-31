#!/usr/bin/env bash
# Sends the .exe files of dist/ to VirusTotal and fails if an engine flags one. The key is the repository's secret VT_API_KEY.
set -euo pipefail
if [ -z "${VT_API_KEY:-}" ]; then
  echo "::warning::Not scanned: the repository has no secret VT_API_KEY"
  exit 0
fi
api=https://www.virustotal.com/api/v3
ask() { curl -sSf --retry 5 --retry-delay 20 --retry-all-errors -H "x-apikey: $VT_API_KEY" "$@"; }
flagged=0
for file in dist/*.exe; do
  id=$(ask -F "file=@$file" "$api/files" | jq -r .data.id)
  for _ in $(seq 30); do
    # The free key allows four requests a minute.
    sleep 30
    report=$(ask "$api/analyses/$id")
    status=$(jq -r .data.attributes.status <<< "$report")
    [ "$status" = completed ] && break
  done
  [ "$status" = completed ] || { echo "::error::VirusTotal did not finish"; exit 1; }
  echo "$file: $(jq -c .data.attributes.stats <<< "$report")"
  echo "https://www.virustotal.com/gui/file/$(sha256sum "$file" | cut -d' ' -f1)"
  bad=$(jq -r '.data.attributes.results[] | select(.category == "malicious" or .category == "suspicious") | "  \(.engine_name): \(.result)"' <<< "$report")
  if [ -n "$bad" ]; then echo "$bad"; flagged=1; fi
done
exit $flagged
