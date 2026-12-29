# Working on dalsegno

Read the docs before changing behaviour: [requirements](docs/requirements.md),
[roadmap](docs/roadmap.md), [decisions](docs/decisions.md) and [design](docs/design/). Work comes
from the issues of the current milestone.

## Rules

- **Public repository (D-19).** Never name the reference stream, its channel or artist; write "the
  reference stream" and use `Example TV` in examples. Fixtures, media, cookies, tokens, webhook
  URLs and real video IDs stay out of commits, PRs and issues. Fragment URLs carry the client
  address, so they are never printed, logged or stored.
- **English** for everything in Git and GitHub.
- **Crates depend downward only** ([architecture](docs/design/architecture.md#workspace)), and
  `cli` reaches `core`, `io` and `store` only through `app` (D-17).
- **Tests never reach YouTube.** Real fixtures load from `DALSEGNO_FIXTURES`, and tests that need
  them skip without it.
- **Every change goes through a PR**, which closes its issue with `Closes #N`.
- **Branches are named `type/topic`**, such as `feat/export-progress`: the type is that of the
  commit (`feat`, `fix`, `docs`, `chore`, `ci`) or `release`, and the topic is a few words in
  kebab-case. Use this name even when a session starts on an assigned branch such as `claude/…`.
  Renovate names its own.
- **Releases follow D-32.** Merging a change of the version in `Cargo.toml` tags and publishes it,
  except `-rc.0`, so raise it only to release. A milestone's run happens on a `-rc.N` first.
- **1.x stays compatible** ([compatibility](docs/compatibility.md), D-37). A pull request that
  changes the schema or deprecates a key or option says so, for the release notes.

## Web UI

`web/` is a Svelte SPA (D-18) that the `server` crate embeds from `web/dist`. To work on it,
run `dalsegno serve` and then `npm run dev` in `web/`: Vite serves the pages and sends `/api`
to `127.0.0.1:8737`, or to `DALSEGNO_API`. A debug build reads `web/dist` from disk, so
`npm run build` is enough to see the change at the service's own address.

## Checks

The same as CI, which runs only the jobs a pull request's changes need, and runs the tests once,
under `cargo llvm-cov`:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo llvm-cov --workspace --ignore-filename-regex 'crates/(cli|e2e-seed)/' --summary-only
```

For `web/`, from that directory, after `npm ci`:

```sh
npm run lint
npm run check
npm test
npm run build
npm audit --audit-level=high
cargo build --package dalsegno --package dalsegno-e2e-seed
npm run e2e
```

`npm run e2e` starts `target/debug/dalsegno serve` twice on temporary data directories, with no
`DALSEGNO_*` setting or config file of your own: one empty for the screens, and one that
`dalsegno-e2e-seed` fills with a synthetic stream, with a temporary library and a fake Plex, for
the flows that end in an export. Both need ffmpeg; `npx playwright install chromium` fetches the
browser once.

For `.github/scripts/`:

```sh
shellcheck .github/scripts/*.sh
.github/scripts/release-test.sh
```

`rust-toolchain.toml` names the Rust version, so a new lint arrives with the update that brings it.

Run them one at a time and stop at the first failure. Never chain checks with commit, push and PR
in one command, so a failure cannot slip through to a PR.
