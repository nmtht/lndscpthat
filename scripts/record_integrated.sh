#!/usr/bin/env bash
# Step recording from real headless render captures and the exported vector PDF.
set -euo pipefail
out="${1:-benchmarks/output}"
doc="$out/integrated-demo-documentation"
pdfinfo "$doc/plan.pdf" | grep -E 'Pages: +1$'
pdftotext -layout "$doc/plan.pdf" "$doc/plan.txt"
grep -q 'SITE PLAN' "$doc/plan.txt"
pdftoppm -scale-to 1800 -png -singlefile "$doc/plan.pdf" "$doc/plan-preview"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
images=("$out/integrated-demo.conceptual.png" "$out/integrated-demo.realistic.png" "$out/integrated-demo.technical.png" "$doc/plan-preview.png")
labels=("01 / Imported concept" "02 / Path edited + PBR preview" "03 / Technical plan view" "04 / Exported A3 drawing and schedule")
for i in 0 1 2 3; do
  ffmpeg -hide_banner -loglevel error -y -loop 1 -i "${images[$i]}" \
    -vf "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2:color=0xe6e8e4,drawtext=fontfile=/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf:text='${labels[$i]}':fontsize=26:fontcolor=white:x=28:y=h-th-22:box=1:boxcolor=black@0.7:boxborderw=9" \
    -t 3 -r 25 -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -an "$scratch/$i.mp4"
  printf "file '%s'\n" "$scratch/$i.mp4" >> "$scratch/concat.txt"
done
ffmpeg -hide_banner -loglevel error -y -f concat -safe 0 -i "$scratch/concat.txt" -c copy -movflags +faststart "$out/integrated-demo.mp4"
ffprobe -v error -show_entries format=duration,size -of default=noprint_wrappers=1 "$out/integrated-demo.mp4"
