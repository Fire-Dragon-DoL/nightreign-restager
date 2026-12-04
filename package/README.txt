Restager (test build)
=====================

Pick an ELDEN RING NIGHTREIGN map by its nightreign-seed-finder.com ID, and record
which map an expedition actually used.

Supported game: nightreign.exe 1.3.3.0. Any other version: the mod does nothing.

INSTALL
  1. Copy the Restager folder next to your .me3 profile.
  2. Add the [[natives]] block from Restager.me3.example to that profile.
  3. Launch through ME3 as usual.

USE
  Choose a map: create Restager\next_seed.json containing, for example,
      {"seedFinderID": "1112"}
  The ID must be the exact string from the website (keep leading zeros).
  It applies to every departure until you change or delete the file.
  Delete it to go back to normal random maps.

  Deep of Night: the requested map's Nightlord is forced too (character
  selection and in-match map). Optional extras; leave one out to let the
  game decide (see next_seed.example.json):
      {"seedFinderID": "1112", "everdark": true, "hidden": "nightlord"}
    everdark   true: Everdark version of the Nightlord, false: normal one
               (ignored for Night Aspect and Dreglord)
    hidden     "map": hide the points of interest on the map
               "nightlord": hide the Nightlord until the final day
               "none": hide neither (the game never hides both)
  Only the host needs the mod in co-op.

  randomizer.html: open it in your browser (double-click; Chrome or Edge
  recommended). Choose a Depth (Normal: equal chances; 1 to 5: the
  game's Deep of Night odds), tick the bosses to pick from (normal and Everdark versions;
  All, None, Normals and Everdarks set the list), a map, whether the map
  is hidden and a special event, then
  "Save next_seed.json" into this folder. Re-roll for another seed. The
  details stay behind "Spoiler"; "Reveal Nightlord" and "Reveal version"
  uncover them one step at a time.
  The address remembers your choices: reload or bookmark the page to
  start from the same ones.

  After each expedition starts (about 45 seconds in), Restager\last_seed.json
  holds the map that was actually used (in Deep of Night also everdark
  and hidden). To replay it:
      copy last_seed.json next_seed.json

  Edits made during an expedition apply to the next departure.

SETTINGS (Restager.ini, all off by default)
  log         = true   writes restager.log (what the mod did and why)
  events_log  = true   writes restager_events.log (Nightlord writes, errors)
  code_dumps  = true   research mode: code_dumps folder and extra logging;
                       makes match start slower
  Changes apply the next time the game starts. If the file is missing, the mod
  creates it with everything off.

PROBLEMS
  Turn on log and events_log, reproduce, and send both files.
