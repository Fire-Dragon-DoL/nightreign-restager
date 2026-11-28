# Research notes

Baseline: 2026-11-28, nightreign.exe 1.3.3.0 (App 1.03.3 / Regulation 1.03.5), Seamless Co-op 1.1.3.

Labels: **[data]** checked against game data dumps, **[source]** read in third-party source or docs, **[live:other]** observed in the live game by another project, **[inferred]** reasoned, **[untested]** not yet observed.

## Map identity

* **[data]** The website's 520 IDs equal the game's `patternId` values, 0–319 and 1000–1199. `LotResultPlayAreaParam` has exactly 520 rows, and each row's ID equals its `patternId` column.
* **[data]** `patternId = floor(setId/1000)*1000 + sum(patternCount of lower MapPatternSet rows in the same thousand-group) + index`. This holds for all 520 patterns: every pattern's `LotResultMapPatternFlag.patternSetId` equals the row derived this way. The formula is from nr-seed-editor; `tools/gen_catalogue.py` re-checks it.
* **[data]** A `MapPatternSet` row ID encodes the Nightlord (tens digit: 0 Gladius … 7 Heolstor, 8 Harmonia, 9 Straghess) and the terrain (units digit: 0 normal, 1 mountaintop, 2 crater, 3 rotted woods, 4 Great Hollow, 5 Noklateo). This agrees with the flags' `targetBoss`/`rareMap` and with the website's `nightlord`/`map_type` for all 520 patterns.
* **[data]** Row weights: base Nightlords 8400 normal and 400 per Shifting Earth for `weight`, and 7600/600 for `chaosMatchWeight`. DLC rows have `weight` 0 but a nonzero `chaosMatchWeight`. So `chaosMatchWeight` is very likely the Deep of Night weight **[inferred]**.
* **[data]** Event flags in `LotResultMapPatternFlag` do not identify a pattern uniquely, so recording cannot rely on event flags alone.

Inputs used: the seed-observer snapshot of `seed_data.json` (dataset 1.03.2, 520 records), and the Nightreign-Recognizer CSV exports of `MapPatternSet`, `LotResultMapPatternFlag` and `LotResultPlayAreaParam` (commit 1d17820, 2026-10-15). The catalogue is regenerated and re-verified by `tools/gen_catalogue.py`. At run time the mod also recomputes the mapping from the live table and logs `coverage: … 520/520`.

## Memory (exe 1.3.3.0)

* **[live:other]** Param repository `[exe+0x3C28880]`. Slot `i` is at `repo + i*0x48`, loaded while `[slot+0x80] > 0`. The file is `[[[slot+0x88]+0x80]+0x80]` (nightclash `params.rs`, MEMORY_MAP §29).
* **[source]** The `.param` layout has the row count as a u16 at `+0xA`, and row entries at `+0x40` of 24 bytes each: `i64 id, i64 dataOffset, i64 nameOffset` (nr-seed-editor `paramtool.py`).
* **[data]** `MapPatternSet` rows are 440 bytes, with `weight` s32 at `+0`, `patternCount` s32 at `+4` and `chaosMatchWeight` s16 at `+0xE`. `LotResultPlayAreaParam` rows are 40 bytes, with `patternId` at `+4`.
* **[live:other]** `WorldChrMan` is `[exe+0x3C0F0A8]`. Its player list is at `+0x9A40` (slots pointer at `+0x18`, slot 0 = local player), and the team type is the u8 at `PlayerIns+0x74`: 1 in the Roundtable, 2 in an expedition (nightclash MEMORY_MAP §1–4).

## Runtime assumptions to confirm with the first live test

1. The draw reads `weight`/`chaosMatchWeight`/`patternCount` from the loaded table at departure time and has not cached them at boot. **[untested]** Log check: `observed reads: … MapPatternSet [...]` around departure, then `MATCHES requested`.
2. In the Deep of Night, the Nightlord is chosen by row weights, or the boosted row also steers it. **[untested]** If the requested Nightlord is not chosen, the log shows `DOES NOT MATCH` with a different Nightlord.
3. The game reads only the chosen pattern's `LotResultPlayAreaParam` row while building the expedition. **[untested]** Log check: `expedition map identified` rather than `ambiguous`.
4. A Seamless guest either receives the host's pattern or derives it from its own, identically modified, table. **[untested]** Compare both logs.

If assumption 1 fails, the captured reader addresses and code bytes in the log point at the draw routine. The next step is then a narrow hook there, for example replacing the drawn pattern ID before dependent state is built. This needs the actual exe bytes, which the log provides.

## Out of scope (unchanged from the plan)

Exact replays, the 32-bit expedition seed, scarabs, Cataclysm camps, loot, event timing, UI and network protocols.
