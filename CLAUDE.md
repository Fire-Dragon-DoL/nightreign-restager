# Restager

ME3 native DLL mod for ELDEN RING NIGHTREIGN that forces the map from
`next_seed.json`, plus `randomizer/`, a single-file web page that writes
`next_seed.json`. See README.md.

## Releases

- `./build.sh` runs the tests and builds everything: the DLL,
  `dist/Restager-<version>.zip` (which includes `randomizer.html`) and
  `docs/randomizer.html`.
- **Every release must update `docs/randomizer.html` and commit it.** GitHub
  Pages serves `docs/` from `main`, so this file is the public randomizer.
  `build.sh` copies the fresh build there; commit it together with the
  release. CI (`.github/workflows/randomizer.yml`) fails when the committed
  file differs from a build of `randomizer/`.
- Keep the versions in step: `Cargo.toml` and `randomizer/package.json`
  (the page shows it in its footer), and the status line in README.md.
- `docs/index.html` redirects to `randomizer.html`, keeping the `#` choices.
