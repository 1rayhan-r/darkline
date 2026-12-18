# Releasing Darkline

One run of **Release** (`.github/workflows/release.yml`) builds, signs and publishes the desktop app
and CLI for macOS, Linux and Windows from one commit of `dev` to Anomaly's release service
(`https://anoma.ly/release/darkline`). The workflow's header describes the security boundary: build
jobs run repository code with no secrets, sign and publish jobs run only `.github/release/` in the
`release` environment, and every artifact is checked against its `SHA256SUMS` digest between jobs.
iOS, Android and the OCR models have their own workflows (`release-ios.yml`, `release-android.yml`,
`release-models.yml`).

## Channels

```ts
Release (push to dev: dev; workflow_dispatch on dev: check | dev | stable)
├─ check    builds, signs and verifies as 0.0.0-dev-<run>, runs the test suite, publishes nothing
├─ dev      every push to dev (except docs, site and Markdown): 0.0.0-dev-<run> on the dev channel
└─ stable   by hand: the Cargo.toml version on the stable channel, mirrored to GitHub Releases
```

- `dev` builds go only to the dev channel (`https://anoma.ly/release/darkline/desktop/dev.json`):
  installs of a dev build, which check every 10 minutes, and `https://dev.anoma.ly/darkline`. The
  issue bot merges its fixes to `dev`, so a dev build is never what the public site offers.
- `stable` is what people get: `https://anoma.ly/darkline` (built from `production`) links only
  the stable channel, the CLI installers default to it, and stable installs check hourly.
- A build follows the channel it was built for (`0.0.0-dev-*` is dev, anything else stable). The
  Update channel setting moves an install to the other channel, and only after the person confirms
  the switch. Versions are display text: each channel has one current release and installs follow
  it.
- `check` is the dry run before a stable release: it also runs the full test suite on Linux, macOS
  and Windows (`test.yml`) and pushes and deletes a throwaway `v0.0.0-test-<run>` tag to prove it
  can tag.

Every channel publishes only signed builds. A stable run fails unless macOS and Windows are both
signed, the test suite passes, the version isn't already tagged on another commit, and
`docs/releases/<version>.md` exists.

## Cutting a stable release

```ts
├─ 1 pre-flight   Release, channel: check, on the tip of dev       publishes nothing
├─ 2 prep PR      version bump + docs/releases/<version>.md
├─ 3 approve      the check run and the notes → a go from Dax or Sebastian
├─ 4 release      merge the prep PR → Release, channel: stable → tag v<version>
└─ 5 site         fast-forward production → Deploy site → download sizes and links
```

1. Pre-flight: `gh workflow run release.yml --ref dev -f channel=check`. Installs on the dev
   channel are already running the candidate.
2. Prep PR: raise `version` in `apps/desktop/Cargo.toml` and `apps/cli/Cargo.toml` (they must
   match, as X.Y.Z) and `Cargo.lock`, and add `docs/releases/<version>.md`, the GitHub release's
   notes.
3. Approve: a stable release needs an explicit go from Dax or Sebastian, given the check run and the
   notes.
4. Release: merge the prep PR, confirm it is the tip of `dev`, then
   `gh workflow run release.yml --ref dev -f channel=stable` and check the run's SHA. It runs the
   test suite again on that commit; once everything is published, the GitHub release creates
   `v<version>` on it. A rerun of the same commit resumes; tags trigger nothing.
5. Site: fast-forward `production` to the released commit. **Deploy site** rebuilds
   `https://anoma.ly/darkline` with the stable release's download sizes; dispatch it on `production`
   when the fast-forward changed no deploy path.

To ramp, halt, roll back or force an update, use the release service's actions (`rollout`, `halt`,
`promote` with a history `sequence`, `required`) from its admin panel or a job with the same OIDC
identity (`anomalyco/release`, docs/publishing.md).