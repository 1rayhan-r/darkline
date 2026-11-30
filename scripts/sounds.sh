#!/usr/bin/env bash
# The app's sounds, from the ElevenLabs takes in apps/desktop/assets/sounds/source (README.md there
# says where they came from): trimmed, faded, set quiet, and made in each platform's format.
#   desktop  apps/desktop/assets/sounds/<name>.wav             16-bit mono 22.05 kHz (include_bytes!)
#   iOS      apps/ios/Sources/Sounds/<name>.caf                 IMA4 (AVAudioPlayer)
#   Android  apps/android/app/src/main/res/raw/sound_<name>.ogg Vorbis (SoundPool)
# Needs ffmpeg. Run from anywhere; it writes the files in place.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
src=$root/apps/desktop/assets/sounds/source
desk=$root/apps/desktop/assets/sounds
ios=$root/apps/ios/Sources/Sounds
android=$root/apps/android/app/src/main/res/raw
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$ios" "$android"

# Every sound peaks here: well under the system's own sounds (about -3 dBFS).
peak=-14
ff() { ffmpeg -nostdin -v error -y "$@"; }

# The boop at a pitch (1 is its own, about B3): resampled, so a higher one is also shorter.
strike() { echo "[0:a]aresample=44100,asetrate=44100*$1,aresample=44100"; }

# A sound's shape: length (s) and where its fade-out starts (s); the first 4 ms fade in.
shape() { echo "atrim=0:$1,afade=t=in:d=0.004,afade=t=out:st=$2:d=$(awk "BEGIN { print $1 - $2 }"):curve=qsin"; }

boop=$src/page-added.mp3
# Page added: the boop alone.
ff -i "$boop" -filter_complex "$(strike 1),$(shape 0.24 0.12)" -ac 1 "$tmp/page-added.wav"
# Agent takes control: a rising major third, a fourth above the boop; letting go is its mirror.
pair() { ff -i "$boop" -filter_complex "$(strike "$1")[a];$(strike "$2"),adelay=90[b];[a][b]amix=inputs=2:normalize=0,$(shape 0.24 0.16)" -ac 1 "$tmp/$3.wav"; }
pair 1.335 1.682 agent-take
pair 1.682 1.335 agent-release

for f in "$tmp"/*.wav; do
  name=$(basename "$f" .wav)
  max=$(ffmpeg -nostdin -i "$f" -af volumedetect -f null - 2>&1 | sed -n 's/.*max_volume: \(-*[0-9.]*\) dB/\1/p')
  gain=$(awk "BEGIN { print $peak - ($max) }")
  ff -i "$f" -af "volume=${gain}dB" -ar 22050 -c:a pcm_s16le -ac 1 -map_metadata -1 -fflags +bitexact -flags:a +bitexact "$desk/$name.wav"
done
# The phones only play the page-added boop (agents are the desktop's).
ff -i "$desk/page-added.wav" -c:a adpcm_ima_qt "$ios/page-added.caf"
ff -i "$desk/page-added.wav" -c:a libvorbis -q:a 3 -map_metadata -1 -fflags +bitexact "$android/sound_page_added.ogg"
ls -l "$desk"/*.wav "$ios"/*.caf "$android"/sound_*.ogg
