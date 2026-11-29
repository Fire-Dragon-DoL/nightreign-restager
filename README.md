# Seed to Map

A native ME3 mod for **ELDEN RING NIGHTREIGN** (PC) that:

1. reads a map ID from `next_seed.json` before each departure and steers the game's map draw to that map, and
2. records the map an expedition actually used in `last_seed.json`.

IDs are the ones shown by [nightreign-seed-finder.com](https://nightreign-seed-finder.com/), for example `000`, `042` or `1105`.

> **Status: 0.2.0, experimental.** The first live test (0.1.0) confirmed that the map draw reads these values at departure, and that the Deep of Night picks the Nightlord before the map. Recording through `LotResultPlayAreaParam` did not work; 0.2.0 also watches `LotResultMapPatternFlag` and `LotResultSmallBaseAndSpot`. Each step has a unit test, but nobody has run the mod in a real session yet. The log tells you whether the requested map was the one you got. See [What is known and what is not](#what-is-known-and-what-is-not).

## Install

Requirements: nightreign.exe **1.3.3.0** (PC App 1.03.3) launched through [Mod Engine 3](https://github.com/garyttierney/me3). It works alongside Seamless Co-op and nighter. It hooks no game code, so load order does not matter.

1. Unzip `SeedToMap-<version>.zip`. You get a `SeedToMap` folder.
2. Put the folder next to your existing `.me3` profile.
3. Add this to the profile:

   ```toml
   [[natives]]
   path = 'SeedToMap/SeedToMap.dll'
   optional = true
   ```
4. Launch as usual. `SeedToMap/seed_to_map.log` appears within a few seconds.

All files live **in the same folder as `SeedToMap.dll`**, whatever the game's working directory is:

| File | Who writes it | Purpose |
| --- | --- | --- |
| `next_seed.json` | you | the map to use for the next departures |
| `last_seed.json` | the mod | the map the last expedition actually used |
| `seed_to_map.log` | the mod | what happened and why (rotates at 4 MiB) |

## Use

```json
{"seedFinderID": "042"}
```

* **Pick a map:** write that into `next_seed.json`. It stays in effect for every departure until you change it.
* **Replay the last map:** `copy last_seed.json next_seed.json`.
* **Back to normal:** delete `next_seed.json`. An empty, malformed or unknown file has the same effect, so a stale value never carries over.
* The ID must be a JSON **string** that exactly matches the website: `"000"` works, `0`, `"0"` and `" 000"` do not. Unknown fields are ignored and duplicate `seedFinderID` keys are rejected.
* Changes made during an expedition apply to the next departure. The current expedition is never touched.
* `last_seed.json` is written once per expedition, about 45 seconds after it starts. It is written only if the observed map is unambiguous. Otherwise the file is **deleted** and the log says why, so an old ID is never mistaken for the current map.

**Co-op (test build):** put the same `next_seed.json` on both PCs. Whether the guest's game follows the host's map choice on its own is not yet established (see below).

## How it works

Nightreign draws a map in two steps. First it picks a `MapPatternSet` row (one row per Nightlord and terrain) by weight: `weight` for regular expeditions, `chaosMatchWeight` for the Deep of Night. Then it picks a pattern within that row. Pattern IDs are numbered by a prefix sum of `patternCount` over the rows, and the website's IDs are exactly those pattern IDs. This was verified for all 520 maps; see [docs/RESEARCH.md](docs/RESEARCH.md).

When a valid request is present and you are in the Roundtable Hold, the mod edits the loaded `MapPatternSet` table in memory:

* the requested row gets weight 30000 and every other drawable row gets weight 1, so the requested row is drawn about 99.9% of the time;
* the requested row is reduced to the single requested pattern. The pattern IDs in front of it are absorbed by the previous row, whose weight is set to 0.

It restores the original values as soon as the request is removed or changed, but only between expeditions. It never patches code, never writes `regulation.bin`, and does not touch nighter's depth.

To record the actual map, it puts guard pages over the per-pattern tables (`LotResultPlayAreaParam`, `LotResultMapPatternFlag`, `LotResultSmallBaseAndSpot`). A table in which the game read exactly one pattern identifies the map; tables it scans in bulk are ignored. When the game reads a row while building the expedition, the mod notes which one. It also logs the reading code's address, registers and code bytes. That is the evidence needed to replace this approach with a direct hook if it turns out to be necessary.

Safety rules:

* The mod is active only on exe 1.3.3.0.
* Both tables must be recognised by their content: row size, row IDs and the pattern ID column. Otherwise nothing is changed.
* Every write is checked by reading it back. A failed write is rolled back, and the game then picks its map normally.
* If another mod changes the same fields, the mod logs it and keeps that mod's values as the new originals.
* If the game reads the watched rows too often, the observer switches itself off.

## Known limitations

* **Patterns 001–019 (Gladius, normal map) and 1001–1004 (Gladius, DLC normal map)** belong to the first row of their numbering group, so there is no earlier row to absorb the offset. For these the mod forces the right Nightlord and terrain row, but the game still picks 1 of 20 (or 1 of 5) maps within it. The log says so when you request one.
* **Deep of Night picks the Nightlord before the map** (confirmed in the first live test: only that Nightlord's rows were read). The request matches only if the game picks the ID's Nightlord. In regular expeditions you choose the Nightlord yourself.
* Things the website does not encode stay random as usual: the first circle, scarabs, Cataclysm camps, merchants, loot and event timing.
* Only exe 1.3.3.0 is supported. Game updates need new verification.

## What is known and what is not

| Claim | Status |
| --- | --- |
| Website ID = game `patternId`. The prefix-sum numbering, Nightlord and terrain agree for all 520 maps. | Verified offline against game param dumps (`tools/gen_catalogue.py`) |
| Param repository at `exe+0x3C28880`, `WorldChrMan` at `exe+0x3C0F0A8`, team type at `+0x74` (exe 1.3.3.0) | Documented by the nightclash project from live sessions; this mod validates them before use |
| The game reads `MapPatternSet` weights and counts at draw time | **Observed live** (0.1.0 log: weighted draw at exe+0x6b3c8a uses `chaosMatchWeight` in Deep of Night) |
| The edited values produce the requested map | **Untested** |
| The guest follows the host's map | **Untested** |
| Recording via guard pages | `LotResultPlayAreaParam` is **not** read at departure (0.1.0). Other tables untested |

## Build

```sh
./build.sh          # tests + DLL + dist/SeedToMap-<version>.zip
```

* **Linux/WSL:** Rust stable, `rustup target add x86_64-pc-windows-gnu`, mingw-w64 (`apt install mingw-w64`), python3.
* **Windows:** Rust stable (MSVC or GNU). `cargo build --release` gives `target/release/seed_to_map.dll`; rename it to `SeedToMap.dll`. `build.sh` also runs in Git Bash.

To regenerate the catalogue from a new website snapshot and param CSV export:

```sh
python3 tools/gen_catalogue.py --seed-data seed_data.json --sets MapPatternSet.csv \
    --flags LotResultMapPatternFlag.csv --play-area LotResultPlayAreaParam.csv
```

## Credits

* Map IDs and data: [Nightreign Seed Finder](https://nightreign-seed-finder.com/) by Artimuz. The embedded catalogue contains only IDs, Nightlord and terrain.
* Pattern numbering: [nr-seed-editor](https://github.com/RedDd771212/nr-seed-editor) (MIT).
* Param dumps: [Nightreign-Recognizer](https://github.com/FireHeartMaster/Nightreign-Recognizer).
* Memory layout of exe 1.3.3.0: [nightclash](https://github.com/notgonnaleo/nightclash) MEMORY_MAP. Facts only; no code was copied.
* Map catalogue and mechanics: [thefifthmatt](https://thefifthmatt.github.io/nightreign/).
