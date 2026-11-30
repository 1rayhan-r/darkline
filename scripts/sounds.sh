#!/usr/bin/env bash
# The app's sounds, made by scripts/sounds.py from the felt-marimba take in
# apps/desktop/assets/sounds/source (README.md there says where it came from), in each platform's
# format at 24 kHz:
#   desktop  apps/desktop/assets/sounds/agent-take.wav, agent-release.wav   16-bit mono (include_bytes!)
#   iOS      apps/ios/Sources/Sounds/page-added.caf                          IMA4 (AVAudioPlayer)
#   Android  apps/android/app/src/main/res/raw/sound_page_added.ogg          Vorbis (SoundPool)
# Needs ffmpeg and uv (for the script's numpy, scipy and pyloudnorm). Writes the files in place.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
desk=$root/apps/desktop/assets/sounds
ios=$root/apps/ios/Sources/Sounds
android=$root/apps/android/app/src/main/res/raw
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$ios" "$android"
uv run -q --no-project --with numpy --with scipy --with pyloudnorm python -I "$root/scripts/sounds.py" "$desk/source/felt-marimba.mp3" "$tmp"
ff() { ffmpeg -nostdin -v error -y "$@"; }
for name in agent-take agent-release; do
  ff -i "$tmp/$name.wav" -ar 24000 -c:a pcm_s16le -map_metadata -1 -fflags +bitexact -flags:a +bitexact "$desk/$name.wav"
done
# The phones only play the page-added note (agents are the desktop's).
ff -i "$tmp/page-added.wav" -ar 24000 -c:a adpcm_ima_qt "$ios/page-added.caf"
ff -i "$tmp/page-added.wav" -ar 24000 -c:a libvorbis -q:a 4 -map_metadata -1 -fflags +bitexact "$android/sound_page_added.ogg"
ls -l "$desk"/*.wav "$ios"/*.caf "$android"/sound_*.ogg
