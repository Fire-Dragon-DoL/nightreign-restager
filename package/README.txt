Seed to Map 0.7.0 (experimental test build)
===========================================

Pick a Deep of Night map by its nightreign-seed-finder.com ID, and record which
map an expedition actually used.

Supported game: nightreign.exe 1.3.3.0 (PC App 1.03.3). Any other version: the mod
logs "unsupported" and does nothing.

INSTALL (both PCs)
  1. Copy the SeedToMap folder next to your .me3 profile.
  2. Add the [[natives]] block from SeedToMap.me3.example to that profile.
  3. Launch through ME3 as usual. SeedToMap\seed_to_map.log appears within seconds.

USE
  Choose a map: create SeedToMap\next_seed.json containing, for example,
      {"seedFinderID": "042"}
  The ID must be the exact string from the website (keep leading zeros).
  It applies to every departure until you change or delete the file.
  Delete it (or break it) to go back to normal random maps.

  After each expedition starts, SeedToMap\last_seed.json holds the map that was
  actually used. To replay it:  copy last_seed.json next_seed.json

  FOR THIS TEST BUILD: put the same next_seed.json on BOTH PCs. It is not yet known
  whether the guest's game follows the host's choice on its own.

  Edits made during an expedition apply to the next departure.

KNOWN IN 0.7
  Regular expeditions: choose the Nightlord the website lists for the ID; the
  mod forces the terrain and the exact map.
  Deep of Night: the requested map is used, but the Nightlord is still the one
  the game rolled (it is chosen before the map). 0.6 logs where the game keeps
  that choice (0.7 unwinds the call chain of the map draw) so the next
  version can force it.
  last_seed.json is written only when the map is certain (always for a matched
  request; for random maps only if the drawn row has a single map).

WHAT TO SEND BACK
  seed_to_map.log and the code_dumps folder (zip it), from both PCs if you can.
  The log says whether the requested map was used ("MATCHES" / "DOES NOT MATCH")
  and which MapPatternSet row the draw picked. code_dumps holds small copies of
  the game code around the map draw, which is what the next version needs.

Full documentation: README.md in the source repository.
