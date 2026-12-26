#!/bin/sh
# Re-render the mockups to 2x PNGs next to their HTML files.
cd "$(dirname "$0")"; D=$(pwd -W)
for f in ${@:-h1-processes h1-processes#zh-tr h2-performance h3-commands h4-startup}; do
"/c/Program Files/Google/Chrome/Application/chrome.exe" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=2 --window-size=1200,760 --virtual-time-budget=8000 --user-data-dir="$TEMP/tm-shot" --screenshot="$D/$(echo $f | tr "#" "-").png" "file:///$D/${f%%#*}.html$(echo $f | grep -o "#.*")" 2>/dev/null
done; ls -la *.png
