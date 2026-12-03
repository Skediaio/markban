# CI and build speed: what was measured, changed and gained

The record of the speed-up of markban's build, test and CI loop (started 2026-12-03), following the
method of the Abrianto pilot. Every number names how it was measured; **M** = measured, **E** = estimated.
Each step lists before, after and the commit.

## Method

1. **Baseline first**: duration per workflow, job and step, and which commands compile the same code twice.
2. **Rank by measured minutes**: the critical-path job first.
3. **One change at a time, measured before and after with the same command.**
4. **Keep generic and project-specific apart** (the last column).

## Baseline (main 766299c, 2026-12-03)

| What | Warm | Typical | |
|---|---|---|---|
| Push/PR CI workflow | none | none | M; the gate is local `cargo xtask ci` |
| `cargo xtask ci` after touching `markban-core` (build server, warm pool slot) | 40 s | | M |
| of which clippy workspace all-targets | 43 s | | M |
| of which `cargo test --workspace` (547 tests) | 15 s | | M; nextest runs the same in 7 s |
| `rcheck` | ~6 s | | M |
| `release.yml` (tags): 4 build jobs | 0.9-2.3 min each | | M; Windows slowest (2.0 min build) |
| `release.yml` release job | 0.1-0.3 min | | M |
| `release.yml` wall clock | | 34 min in run 46513523523 | M; runner queueing, the jobs took 1-2 min |
| `viewer-image.yml` (push to main with crate changes, tags) | | 5-15 min per run | M |
| of which `docker/build-push-action` | | 13.9 min in run 46643495292 | M; `cargo install dioxus-cli` + `dx build` inside Docker, the gha cache often misses |
| Images built per release | | 2-3 within one minute (main push + tag push) | M; each a full rebuild (runs 46643495292, 46643487509, 46643447262) |
| `release.yml` `viewer` job (new on the `markban view` branch) | | ~5 min `cargo install dioxus-cli` + `dx build` | E |

## Changes

| # | Change | Before | After | Commit | Generic / markban-specific |
|---|---|---|---|---|---|
| 1 | One web build per workflow run: `web-build.yml` (reusable) used by `release.yml` and `viewer-image.yml`; dx restored from the cache instead of compiled | `viewer` job in release.yml and the Docker build each compile dx and the viewer | viewer image run 47090820209 (dx cache cold): 10.7 min, of which dx compile 6.3 and the bundle 2.7 (M); run 47092789390 (dx cache warm): 5.5 min, bundle 4.0 (M) | e00bb01 | generic (build once, share through a reusable workflow) |
| 2 | `runtime.Dockerfile` copies the prebuilt `web/` into the same `debian:bookworm-slim` runtime; the web build runs in a `rust:1-bookworm` container | image build 5-15 min (13.9 min compile in Docker) | image job 0.5-0.7 min (runs 47090820209, 47092789390, M); the web build is its own job | e00bb01 | generic |
| 3 | `concurrency` per ref, and tags wait for the commit image and add `X.Y.Z` and `X.Y` to it | 2-3 full image builds per release | one build per commit; the tag run only runs `imagetools create` (the tag path to be measured at the next release) | e00bb01 | generic |
| 4 | `cargo xtask ci` runs the tests under nextest (falls back to `cargo test`) | test step 20-23 s (`cargo test --workspace`, M, repeated twice) | 11 s (`cargo nextest run --workspace`, M, repeated twice); whole `cargo xtask ci` 40 s -> 22 s warm (M) | this branch | generic |
| 5 | Cache for the release build matrix | 1-2 min per target | not done: release binaries are cheap and a release build from a clean tree is the safer artifact | | generic |

### Notes

- **Prebuilt dx does not work here.** The `dx` 0.7.10 release binary needs glibc 2.39 (`objdump -T`), and
  `taiki-e/install-action` has no `dioxus-cli` manifest. The `server` binary must run on bookworm (glibc
  2.36), so the web build has to run in a `rust:1-bookworm` container, where that dx cannot start.
  `web-build.yml` therefore compiles dx once in that container and caches `~/.cargo/bin/dx` under
  `dx-0.7.10-bookworm-<arch>`; a cache miss costs the compile (195 s on the build server, M; a GitHub runner is slower), a hit costs seconds. The job also fails when
  `server` needs a glibc symbol newer than 2.36.
- **Bookworm check (M, 2026-12-03)**: in `rust:1-bookworm` on the build server, dx compiled in 195 s and
  `dx build -p markban-app --release --web` took 84 s; the `server` needs at most GLIBC_2.34. The output built
  into `runtime.Dockerfile` here started, answered `/healthz` and `/` with 200 and `server --healthcheck`
  exited 0. The workflows themselves are not run yet.
- **Doctests**: the workspace has none that compile (the fences in `markban-server` are `text` and `toml`),
  so `xtask ci` has no `--doc` pass. Add one when the first doctest appears.
- Step 4 measured on the build server, pool slot, `touch crates/markban-core/src/lib.rs` before every run.
  The first `cargo xtask ci` of the session took 102 s (the slot had to rebuild); the warm repeat took 22 s.
