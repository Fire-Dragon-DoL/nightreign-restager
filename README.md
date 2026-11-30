# Restager

A native ME3 mod for **ELDEN RING NIGHTREIGN** (PC) that:

1. reads a map ID from `next_seed.json` before each departure and steers the game's map draw to that map, and
2. records the map an expedition actually used in `last_seed.json`.

IDs are the ones shown by [nightreign-seed-finder.com](https://nightreign-seed-finder.com/), for example `000`, `042` or `1105`.

> **Status: 0.4.0, experimental.** Live tests on exe 1.3.3.0 established how the draw works (`exe+0x6b2aa0`): it picks a `MapPatternSet` row by weight from the Nightlord's rows, then one map from a set → map cache built at boot (`[[exe+0x3c13258]+0xc28]`). 0.4.0 forces the row by weight and pins the map by redirecting that row's cache entries to the requested map. In the Deep of Night the Nightlord is chosen before the draw; 0.5.0 boosts and pins every row of the requested terrain for every Nightlord, so the draw lands on the requested map whatever Nightlord was rolled (whether the fight follows the map's Nightlord is under test).

## Install

Requirements: nightreign.exe **1.3.3.0** (PC App 1.03.3) launched through [Mod Engine 3](https://github.com/garyttierney/me3). It works alongside Seamless Co-op and nighter. It hooks no game code, so load order does not matter.

1. Unzip `Restager-<version>.zip`. You get a `Restager` folder.
2. Put the folder next to your existing `.me3` profile.
3. Add this to the profile:

   ```toml
   [[natives]]
   path = 'Restager/Restager.dll'
   optional = true
   ```
4. Launch as usual. Logging is off by default; enable it in `Restager/Restager.ini` (`log`, `events_log`, `code_dumps`).

All files live **in the same folder as `Restager.dll`**, whatever the game's working directory is:

| File | Who writes it | Purpose |
| --- | --- | --- |
| `next_seed.json` | you | the map to use for the next departures |
| `last_seed.json` | the mod | the map the last expedition actually used |
| `restager.log` | the mod | what happened and why (rotates at 4 MiB) |

## Use

```json
{"seedFinderID": "042"}
```

* **Pick a map:** write that into `next_seed.json`. It stays in effect for every departure until you change it.
* **Replay the last map:** `copy last_seed.json next_seed.json`.
* **Back to normal:** delete `next_seed.json`. An empty, malformed or unknown file has the same effect, so a stale value never carries over.
* The ID must be a JSON **string** that exactly matches the website: `"000"` works, `0`, `"0"` and `" 000"` do not. Unknown fields are ignored and duplicate `seedFinderID` keys are rejected.
* **Deep of Night options (test build):** add any of these booleans next to the ID. Leave one out (or set it to `null`) to let the game decide.

  ```json
  {"seedFinderID": "1112", "everdark": true, "hiddenMap": false, "hiddenNightlord": false}
  ```

  * `everdark`: fight the Everdark version of the Nightlord, or the normal one. Ignored for Heolstor (Night Aspect) and Straghess (Dreglord), which have no Everdark version.
  * `hiddenMap`: hide the points of interest on the map, or show them.
  * `hiddenNightlord`: hide the Nightlord until the final day, or show it.
  * The game hides the map or the Nightlord, never both, so `hiddenMap` and `hiddenNightlord` cannot both be `true`.
  * Anything other than `true`, `false` or `null` makes the whole file invalid (see the log).
* Changes made during an expedition apply to the next departure. The current expedition is never touched.
* In Deep of Night, `last_seed.json` also records `everdark`, `hiddenMap` and `hiddenNightlord` as the expedition used them, so copying it to `next_seed.json` replays the whole setup. Everdark is left out for Night Aspect and Dreglord.
* `last_seed.json` is written once per expedition, about 45 seconds after it starts. It is written only if the observed map is unambiguous. Otherwise the file is **deleted** and the log says why, so an old ID is never mistaken for the current map.

**Co-op (test build):** the guest's game follows the host's map. Since 0.20 the host also changes the Nightlord at the roll itself (Deep of Night), so the guest sees the same Nightlord without the mod (tested with 1112: the guest saw Balancers and the right map). Only the host needs Restager.

## How it works

Nightreign draws a map in two steps. First it picks a `MapPatternSet` row (one row per Nightlord and terrain) by weight: `weight` for regular expeditions, `chaosMatchWeight` for the Deep of Night. Then it picks a pattern within that row. Pattern IDs are numbered by a prefix sum of `patternCount` over the rows, and the website's IDs are exactly those pattern IDs. This was verified for all 520 maps; see [docs/RESEARCH.md](docs/RESEARCH.md).

When a valid request is present and you are in the Roundtable Hold, the mod edits the loaded `MapPatternSet` table in memory:

* every row with the requested terrain (for every Nightlord) gets weight 30000 and every other drawable row gets weight 1, so the draw lands on a row of that terrain about 99.9% of the time;
* every entry of the game's set → map cache that belongs to those rows is pointed at the requested map, so whichever entry the game picks, it gets that map. Only the map value changes, never the cache's keys.

It restores the original values as soon as the request is removed or changed, but only between expeditions. It never patches code, never writes `regulation.bin`, and does not touch nighter's depth.

To record the actual map, it puts guard pages over the per-pattern tables (`LotResultPlayAreaParam`, `LotResultMapPatternFlag`, `LotResultSmallBaseAndSpot`). A table in which the game read exactly one pattern identifies the map; tables it scans in bulk are ignored. When the game reads a row while building the expedition, the mod notes which one. It also logs the reading code's address, registers and code bytes. That is the evidence needed to replace this approach with a direct hook if it turns out to be necessary.

Safety rules:

* The mod is active only on exe 1.3.3.0.
* Both tables must be recognised by their content: row size, row IDs and the pattern ID column. Otherwise nothing is changed.
* Every write is checked by reading it back. A failed write is rolled back, and the game then picks its map normally.
* If another mod changes the same fields, the mod logs it and keeps that mod's values as the new originals.
* If the game reads the watched rows too often, the observer switches itself off.

## Known limitations

* Recording only writes `last_seed.json` when the map is certain: always for a matched request, and for random runs only when the drawn row lists a single map. Otherwise the file is removed and the log names the candidate maps.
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
./build.sh          # tests + DLL + dist/Restager-<version>.zip
```

* **Linux/WSL:** Rust stable, `rustup target add x86_64-pc-windows-gnu`, mingw-w64 (`apt install mingw-w64`), python3.
* **Windows:** Rust stable (MSVC or GNU). `cargo build --release` gives `target/release/restager.dll`; rename it to `Restager.dll`. `build.sh` also runs in Git Bash.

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
