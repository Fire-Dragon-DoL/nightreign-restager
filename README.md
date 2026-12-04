# Restager

A native ME3 mod for **ELDEN RING NIGHTREIGN** (PC) that:

1. reads a map ID from `next_seed.json` before each departure and steers the game's map draw to that map, and
2. records the map an expedition actually used in `last_seed.json`.

IDs are the ones shown by [nightreign-seed-finder.com](https://nightreign-seed-finder.com/), for example `000`, `042` or `1105`.

> **Status: 1.4.0.** Tested live on exe 1.3.3.0: the requested map is used in regular expeditions and the Deep of Night, the Nightlord follows the seed (also for a co-op guest without the mod), and the `"everdark"`, hidden map and hidden Nightlord options all work.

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
* **Deep of Night options:** add either of these next to the ID. Leave one out (or set it to `null`) to let the game decide.

  ```json
  {"seedFinderID": "1112", "everdark": true, "hidden": "nightlord"}
  ```

  * `everdark`: `true` for the Everdark version of the Nightlord, `false` for the normal one. Ignored for Heolstor (Night Aspect) and Straghess (Dreglord), which have no Everdark version.
  * `hidden`: `"map"` hides the points of interest on the map, `"nightlord"` hides the Nightlord until the final day, `"none"` hides neither. The game hides one or the other, never both.
  * Any other value makes the whole file invalid (see the log).
* Changes made during an expedition apply to the next departure. The current expedition is never touched.
* In Deep of Night, `last_seed.json` also records `everdark` and `hidden` as the expedition used them, so copying it to `next_seed.json` replays the whole setup. Everdark is left out for Night Aspect and Dreglord.
* `last_seed.json` is written once per expedition, about 45 seconds after it starts. It is written only if the observed map is unambiguous. Otherwise the file is **deleted** and the log says why, so an old ID is never mistaken for the current map.

**Co-op (test build):** the guest's game follows the host's map. Since 0.20 the host also changes the Nightlord at the roll itself (Deep of Night), so the guest sees the same Nightlord without the mod (tested with 1112: the guest saw Balancers and the right map). Only the host needs Restager.

## Randomizer

The zip includes `randomizer.html`, a single page that works offline: double-click it to open it from the mod folder (`file://`). Choose:

* **Depth:** Normal gives every ticked boss the same chance; Depth 1 to 5 uses the game's Deep of Night odds for that Depth (Everdark bosses from Depth 2), from the community sheet for Nightreign + The Forsaken Hollows 1.03.2. Each ticked boss shows its chance;
* **Bosses:** tick the ones to pick from, each Nightlord in its normal and Everdark version (Night Aspect and Dreglord have no Everdark). **All**, **None**, **Normals** and **Everdarks** set the list in one click;
* **Map:** random, Normal, Mountaintop, Crater, Rotted Woods, Great Hollow or Noklateo;
* **Hidden map:** random (hidden 1 time in 7), yes or no (always no for Great Hollow);
* **Special event:** random, none, or a specific one such as Balancers Raid or Meteor Strike. Random keeps the events as common as they are among the matching seeds.

It picks a matching Seed Finder seed, shows it (Re-roll for another), and **Save next_seed.json** writes `{"seedFinderID", "everdark", "hidden"}` for Restager. In Chrome and Edge you can save straight into the Restager folder; other browsers download the file. The seed's details stay behind a Spoiler section; **Reveal Nightlord** and then **Reveal version** uncover them one step at a time. The Nightlord is never hidden in this mode. Options with no matching seed are disabled.

The page keeps your choices in its address (the part after `#`, base64-encoded so it doesn't spoil them at a glance): reload or bookmark it to start from the same choices.

Source: `randomizer/` (React, Vite with vite-plugin-singlefile, vitest, Playwright). `pnpm test` runs the unit tests, `pnpm test:e2e` checks the built page over `file://` in Chrome.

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

* **All platforms:** Node 22+ and pnpm 10 for `randomizer.html`.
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
