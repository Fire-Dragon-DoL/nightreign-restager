#!/usr/bin/env bash
# Build and package Restager.
#
#   ./build.sh            run tests, build the Windows DLL and randomizer.html,
#                         write dist/Restager-<version>.zip and docs/randomizer.html
#   ./build.sh --no-test  skip the unit tests
#
# Works on Linux/WSL (cross-compiles with mingw-w64) and on Windows in Git Bash
# (native MSVC or GNU toolchain). Requirements are listed in README.md.
set -euo pipefail
cd "$(dirname "$0")"

run_tests=1
[[ "${1:-}" == "--no-test" ]] && run_tests=0

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) target=""; dll=target/release/restager.dll ;;
  *) target="x86_64-pc-windows-gnu"; dll=target/$target/release/restager.dll ;;
esac

if (( run_tests )); then
  echo "== unit tests"
  cargo test --quiet
fi

echo "== building DLL${target:+ for $target}"
if [[ -n "$target" ]]; then
  cargo build --release --target "$target"
else
  cargo build --release
fi

echo "== building randomizer.html"
command -v pnpm >/dev/null || { echo "pnpm is required to build randomizer/ (see README)" >&2; exit 1; }
(
  cd randomizer
  pnpm install --frozen-lockfile --silent
  if (( run_tests )); then pnpm --silent test; fi
  pnpm --silent build
)

echo "== packaging"
out=dist/Restager
rm -rf "$out" && mkdir -p "$out"
cp "$dll" "$out/Restager.dll"
cp randomizer/dist/index.html "$out/randomizer.html"
# GitHub Pages serves docs/ from main: keep the published page in step.
cp randomizer/dist/index.html docs/randomizer.html
cp package/next_seed.example.json package/README.txt package/Restager.me3.example package/Restager.ini "$out/"
zip_path="dist/Restager-$version.zip"
rm -f "$zip_path"
python3 - "$zip_path" <<'PY'
import os, sys, zipfile
dest = sys.argv[1]
with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED) as z:
    for root, _, files in os.walk("dist/Restager"):
        for f in sorted(files):
            p = os.path.join(root, f)
            z.write(p, os.path.relpath(p, "dist"))
print("wrote", dest)
PY
