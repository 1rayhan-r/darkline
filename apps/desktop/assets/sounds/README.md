# The app's sounds

Three sounds, made from one ElevenLabs take by `scripts/sounds.sh` (needs ffmpeg), which writes
the desktop's WAVs here, iOS's `apps/ios/Sources/Sounds/page-added.caf` and Android's
`apps/android/app/src/main/res/raw/sound_page_added.ogg`. When each one plays, and when it
doesn't, is in `apps/desktop/src/sounds.rs`.

| File | Plays when | Made from |
| --- | --- | --- |
| `page-added.wav` | the phone scanner's Auto-capture adds a page | the take as it is, 240 ms |
| `agent-take.wav` | an agent takes control of a window (desktop) | the take, two strikes a major third apart, rising |
| `agent-release.wav` | the agent finishes, is stopped or goes quiet (desktop) | the same two strikes, falling |

Each peaks at -14 dBFS: well under the system's own sounds.

## The source

`source/page-added.mp3` is take 3 of 4 from ElevenLabs Sound Effects (`eleven_text_to_sound_v3`,
duration 0.5 s, prompt influence 0.6), generated on 2026-11-30 in the flow "Derringer sounds"
(flow `ugO1UjHC9C4EC3wHggvC`, node `LC9IiuBeNOIwJYj0QnNN`, generation `b3cXjhzJghFal8h3iweN`),
with this prompt:

> A single soft, warm, rounded wooden marimba boop, very short, gentle attack, close-mic, no reverb tail

That flow also has takes for prompts asking for a rising pair, a falling pair and a chord. None of
the pairs had two distinct strikes in the right direction, so both agent sounds are built from the
boop instead, which also keeps the three sounds one family. The chord was for a "long task done"
sound that was left out.
