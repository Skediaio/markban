# Releasing

## Versions

- **One version for the software.** All crates share the workspace version in `Cargo.toml`; a release is the
  git tag `vX.Y.Z` on `main`. The npm packages in `packages/` are private and are not versioned separately
  until they are published.
- **Semantic Versioning, before 1.0:** a **minor** (`0.3.0`) for new features and for anything that breaks
  the CLI, its JSON output, the server API or a command's parameters; a **patch** (`0.2.1`) for fixes only.
- **The board format has its own version** (`markban: 0.1` in `board.md`). It changes only through
  `spec/SPEC.md`. A release that reads or writes a new format version is a minor and says so in the changelog.

## Cycle

- **A finished milestone is a minor release.** When a milestone in `docs/roadmap.md` is done and the gate is
  green, it ships. There is no fixed calendar.
- **A fix that users notice is a patch release**, shipped as soon as it is on `main`.
- **Every change worth telling a user goes under `## Unreleased` in `CHANGELOG.md`** in the same commit,
  under Added, Changed, Fixed or Removed.

## Steps

1. `main` is up to date and green: `cargo xtask ci`.
2. `scripts/release.sh X.Y.Z` sets the version in `Cargo.toml` and `Cargo.lock`, turns `## Unreleased` into
   `## [X.Y.Z] - <today>`, commits `chore(release): vX.Y.Z` and creates the annotated tag `vX.Y.Z`. It does
   not push.
3. Push the commit and then the tag: `git push origin main && git push origin vX.Y.Z`.
4. The tag starts `.github/workflows/release.yml`: CLI binaries for four targets and `SKILL.md` on a GitHub
   release whose notes are that version's changelog section. `viewer-image.yml` publishes
   `ghcr.io/skediaio/markban-viewer:X.Y.Z` and `:X.Y`: it waits for the image of the tagged commit that the
   `main` push builds and adds the tags to it, and builds only when that image never appears.
   The CLI jobs embed the viewer: a first job (`web-build.yml`, the same one `viewer-image.yml` uses) builds the
   web bundle (`dx build -p markban-app --release --web`) in a `rust:1-bookworm` container, and each target
   builds `markban-cli --features viewer` with `MARKBAN_VIEWER_DIST` set to its `public/`. Release binaries
   are built without a cache (1-2 min each); there is no rule against one, it is not worth it yet.
5. Check the release page and that `install.sh` picks up the new version (`markban --version`).

## What a release ships

| Artifact | Where | Tags |
|---|---|---|
| `markban` CLI binaries with `markban view` (Linux musl, macOS arm64 and x86_64, Windows) | GitHub release | `vX.Y.Z`, also `latest` for `install.sh` |
| Agent skill `SKILL.md` | GitHub release | same |
| Viewer image | `ghcr.io/skediaio/markban-viewer` | `X.Y.Z`, `X.Y`; `latest` and the commit SHA follow `main` |
