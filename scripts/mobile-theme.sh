#!/bin/sh
# The mobile apps' colours from Rune's theme (rune-theme-opencode's assets/theme.json, at the rev
# Cargo.lock has for it): Android's (apps/android/app/src/main/kotlin/reader/app/ui/RuneColors.kt)
# and iOS's asset catalog colour sets (apps/ios/Sources/Assets.xcassets/<Name>.colorset), then the
# stamp scripts/guardrails.sh checks (apps/mobile-theme.sum). Run it after moving Rune's rev, or to
# take another of its colours (the list below).
#   scripts/mobile-theme.sh
set -eu
cd "$(dirname "$0")/.."
. scripts/mobile-sum.sh
manifest=$(cargo metadata --format-version 1 | grep -o '"manifest_path":"[^"]*/themes/opencode/Cargo.toml"' | head -1 | cut -d'"' -f4)
theme=$(dirname "$manifest")/assets/theme.json
[ -f "$theme" ] || { echo "no Rune theme at $theme" >&2; exit 2; }
rev=$(grep -A2 '^name = "rune-theme-opencode"' Cargo.lock | sed -n 's/.*#\([0-9a-f]\{7\}\).*/\1/p')

# The colours taken: the apps' name, then the theme's key in each appearance's section; a key
# "shadow:<name>:<n>" is the n-th colour of one of the theme's shadows (its layers, in order).
COLOURS='
bgBase v2-background-bg-base
bgDeep v2-background-bg-deep
layer01 v2-background-bg-layer-01
layer02 v2-background-bg-layer-02
layer03 v2-background-bg-layer-03
text v2-text-text-base
textMuted v2-text-text-muted
textFaint v2-text-text-faint
icon v2-icon-icon-base
border v2-border-border-base
borderMuted v2-border-border-muted
borderStrong v2-border-border-strong
accent v2-background-bg-accent
textAccent v2-text-text-accent
focus v2-border-border-focus
danger v2-state-fg-danger
dangerBg v2-state-bg-danger
contrast v2-background-bg-contrast
onContrast v2-text-text-contrast
buttonNeutral v2-background-bg-button-neutral
buttonNeutralTop shadow:v2-elevation-button-neutral:1
buttonNeutralRing shadow:v2-elevation-button-neutral:2
buttonNeutralShadow shadow:v2-elevation-button-neutral:3
amber9 amber-light-9
'
# iOS's colour sets: the apps' name, then its set's name (AccentColor, the tint: Rune's text; none
# other named Accent: Xcode's asset symbols drop a trailing Color, so it would clash with the tint's).
IOS='
text AccentColor
accent RuneAccent
contrast Contrast
onContrast OnContrast
buttonNeutral ButtonNeutral
buttonNeutralTop ButtonNeutralTop
buttonNeutralRing ButtonNeutralRing
buttonNeutralShadow ButtonNeutralShadow
bgBase BgBase
layer01 Layer01
layer02 Layer02
layer03 Layer03
textMuted TextMuted
textFaint TextFaint
icon Icon
border Border
borderStrong BorderStrong
danger Danger
'

# Each "<appearance> <key> <#rrggbbaa>" in the theme: its colours, then each shadow's layers numbered.
all=$(awk '
  /^ "(light|dark)": \{/ { split($1, a, "\""); sec = a[2]; next }
  /^ "shadows": \{/ { sec = ""; sh = 1; next }
  sh && /^  "(light|dark)": \{/ { split($1, a, "\""); sec = a[2]; next }
  /^ ?\}/ { if (!sh) sec = "" }
  sec != "" && /^   ?"[^"]+": "/ {
    split($0, p, "\""); key = p[2]; val = p[4]
    if (!sh) { print sec, key, val; next }
    n = split(val, layer, ",")
    for (i = 1; i <= n; i++) { match(layer[i], /#[0-9a-f]+/); print sec, "shadow:" key ":" i, substr(layer[i], RSTART, RLENGTH) }
  }' "$theme")
pick() { printf '%s\n' "$all" | awk -v s="$1" -v k="$2" '$1 == s && $2 == k { print $3; exit }'; }
# #rrggbb[aa] as RRGGBBAA.
hex() { v=$(echo "$1" | tr a-f A-F | sed 's/^#//'); [ ${#v} = 6 ] && v=${v}FF; echo "$v"; }

kt=apps/android/app/src/main/kotlin/reader/app/ui/RuneColors.kt
{
  echo "// Made by scripts/mobile-theme.sh from Rune's theme (rune-theme-opencode $rev): edit the script, not this."
  echo "package reader.app.ui"
  echo
  echo "import androidx.compose.ui.graphics.Color"
  for a in light dark; do
    echo
    [ $a = light ] && obj=RuneLight || obj=RuneDark
    echo "/** Rune's colours, $a. */"
    echo "internal object $obj {"
    printf '%s\n' "$COLOURS" | while read -r name key; do
      [ -n "$name" ] || continue
      v=$(pick $a "$key"); [ -n "$v" ] || { echo "no $key in Rune's $a theme" >&2; exit 2; }
      v=$(hex "$v")
      echo "    val $name = Color(0x$(echo "$v" | cut -c7-8)$(echo "$v" | cut -c1-6))"
    done
    echo "}"
  done
} > "$kt.tmp"
mv "$kt.tmp" "$kt"

# A colour set: Rune's light value, then its dark one for the dark appearance.
# The shell reads the hex byte: awks differ (mawk and gawk read "0x…" as 0, BSD awk as hex).
component() { awk -v n="$(printf '%d' "0x$1")" 'BEGIN { printf "%.3f", n / 255 }'; }
colour() {
  v=$(hex "$1")
  printf '"color" : { "color-space" : "srgb", "components" : { "alpha" : "%s", "blue" : "%s", "green" : "%s", "red" : "%s" } }' \
    "$(component $(echo $v | cut -c7-8))" "$(component $(echo $v | cut -c5-6))" "$(component $(echo $v | cut -c3-4))" "$(component $(echo $v | cut -c1-2))"
}
printf '%s\n' "$IOS" | while read -r name set; do
  [ -n "$name" ] || continue
  key=$(printf '%s\n' "$COLOURS" | awk -v n="$name" '$1 == n { print $2 }')
  d=apps/ios/Sources/Assets.xcassets/$set.colorset; mkdir -p "$d"
  cat > "$d/Contents.json" <<EOF
{
  "colors" : [
    { $(colour "$(pick light "$key")"), "idiom" : "universal" },
    { "appearances" : [ { "appearance" : "luminosity", "value" : "dark" } ], $(colour "$(pick dark "$key")"), "idiom" : "universal" }
  ],
  "info" : { "author" : "scripts/mobile-theme.sh", "version" : 1 }
}
EOF
done

# Every colour made, and none all zeros in both appearances (one can be clear in one: a shadow's
# top in light): a missing key or a hex read as 0 leaves no stamp, and fails.
n=$(printf '%s\n' "$COLOURS" | grep -c .)
[ "$(grep -c '= Color(0x[0-9A-F]\{8\})$' "$kt")" = $((2 * n)) ] || { echo "mobile-theme.sh: $kt is missing colours" >&2; exit 1; }
zero=$(awk '$4 == "Color(0x00000000)" { z[$2]++ } END { for (k in z) if (z[k] == 2) print k }' "$kt")
[ -z "$zero" ] || { echo "mobile-theme.sh: $kt has colours all zero:" $zero >&2; exit 1; }
num='"[0-9]\.[0-9]\{3\}"'
printf '%s\n' "$IOS" | while read -r name set; do
  [ -n "$name" ] || continue
  c=$(grep -o "\"alpha\" : $num, \"blue\" : $num, \"green\" : $num, \"red\" : $num" "apps/ios/Sources/Assets.xcassets/$set.colorset/Contents.json" || true)
  [ "$(printf '%s\n' "$c" | grep -c .)" = 2 ] && printf '%s\n' "$c" | grep -vq '"0\.000".*"0\.000".*"0\.000".*"0\.000"' || { echo "mobile-theme.sh: $set's colours are missing or all zero" >&2; exit 1; }
done

mobile_theme_sum > apps/mobile-theme.sum
