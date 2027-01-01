#!/bin/bash
set -u
cd -- "$(dirname -- "$0")" || exit 1
out="GPU-report-$(date +%Y%m%d-%H%M%S)-$$"
./studio --benchmark-gpu --output "$out"
result=$?
echo "Report: $out/report.json"
echo "Exit status: $result"
read -r -p 'Press Return to close.' _
exit "$result"
