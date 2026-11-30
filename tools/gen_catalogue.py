#!/usr/bin/env python3
"""Generate data/catalogue.json and data/reference/map_pattern_sets.csv.

Inputs (pass paths explicitly; nothing is downloaded):
  --seed-data   nightreign-seed-finder.com seed_data.json, or a snapshot that
                contains it under a "seeds" key (e.g. the nightreign-seed-observer
                bundle data/nightreign-data.json)
  --sets        MapPatternSet.csv exported from the game's regulation (Smithbox CSV)
  --flags       LotResultMapPatternFlag.csv (optional, cross-check)
  --play-area   LotResultPlayAreaParam.csv (optional, cross-check)

The script refuses to write anything unless every website ID maps to exactly one
game pattern and the Nightlord and terrain agree. See docs/RESEARCH.md.
"""
import argparse
import collections
import csv
import hashlib
import json
import sys

NIGHTLORDS = {
    "1_Gladius": 0, "2_Adel": 1, "3_Gnoster": 2, "4_Maris": 3, "5_Libra": 4,
    "6_Fulghor": 5, "7_Caligo": 6, "8_Heolstor": 7, "9_Balancers": 8, "10_Greg": 9,
}
TERRAINS = {"Normal": 0, "Mountaintop": 1, "Crater": 2, "Rotted": 3, "Great Hollow": 4, "Noklateo": 5}


def website_id(pattern_id: int) -> str:
    return "%03d" % pattern_id if pattern_id < 1000 else str(pattern_id)


def derive(sets):
    """patternId -> setId using the game's per-thousand-group prefix sum."""
    out, prefix = {}, collections.defaultdict(int)
    for s in sorted(sets, key=lambda r: r["id"]):
        group = s["id"] // 1000 * 1000
        for i in range(s["count"]):
            out[group + prefix[group] + i] = s["id"]
        prefix[group] += s["count"]
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed-data", required=True)
    ap.add_argument("--sets", required=True)
    ap.add_argument("--flags")
    ap.add_argument("--play-area")
    ap.add_argument("--out", default="data/catalogue.json")
    ap.add_argument("--sets-out", default="data/reference/map_pattern_sets.csv")
    a = ap.parse_args()

    raw = open(a.seed_data, "rb").read()
    doc = json.loads(raw)
    seeds = doc["seeds"] if isinstance(doc, dict) else doc
    ids = [r["seed_id"] for r in seeds]
    if len(ids) != len(set(ids)):
        sys.exit("duplicate seed_id in website data")

    sets = [
        {"id": int(r["ID"]), "weight": int(r["weight"]), "count": int(r["patternCount"]),
         "chaos": int(r["chaosMatchWeight"])}
        for r in csv.DictReader(open(a.sets, newline=""))
    ]
    mapping = derive(sets)
    errors = []

    if {website_id(p) for p in mapping} != set(ids):
        errors.append("website IDs and derived game pattern IDs differ")

    catalogue = []
    for r in sorted(seeds, key=lambda r: int(r["seed_id"])):
        sid = r["seed_id"]
        pid = int(sid)
        if website_id(pid) != sid:
            errors.append(f"non-canonical id {sid!r}")
            continue
        set_id = mapping.get(pid)
        nl = NIGHTLORDS.get(r["nightlord"])
        tr = TERRAINS.get(r["map_type"])
        if set_id is None or nl is None or tr is None:
            errors.append(f"{sid}: unmapped ({r['nightlord']}, {r['map_type']})")
            continue
        if set_id % 1000 // 10 != nl or set_id % 10 != tr:
            errors.append(f"{sid}: set {set_id} disagrees with {r['nightlord']}/{r['map_type']}")
        event = r.get("Event") or r.get("special_event") or ""
        catalogue.append({"id": sid, "nightlord": nl, "terrain": tr, "set": set_id, "event": event})

    if a.flags:
        per = collections.defaultdict(set)
        for f in csv.DictReader(open(a.flags, newline="")):
            per[int(f["patternId"])].add((int(f["patternSetId"]), int(f["targetBoss"]), int(f["rareMap"])))
        for p, s in mapping.items():
            want = {(s, s % 1000 // 10, s % 10)}
            if per.get(p) != want:
                errors.append(f"flags disagree for pattern {p}: {per.get(p)} != {want}")
    if a.play_area:
        rows = list(csv.DictReader(open(a.play_area, newline="")))
        if {int(r["ID"]) for r in rows} != set(mapping) or any(r["ID"] != r["patternId"] for r in rows):
            errors.append("LotResultPlayAreaParam row IDs are not exactly the pattern IDs")

    if errors:
        sys.exit("verification failed:\n  " + "\n  ".join(errors[:30]))

    meta = {
        "source": "Nightreign Seed Finder by Artimuz, https://nightreign-seed-finder.com/ (seed_data.json)",
        "inputFile": a.seed_data.replace("\\", "/").split("/")[-1],
        "inputSha256": hashlib.sha256(raw).hexdigest(),
        "datasetVersion": (doc.get("meta", {}) or {}).get("datasetVersion") if isinstance(doc, dict) else None,
        "count": len(catalogue),
        "fields": "id = website seedFinderID = game patternId; nightlord 0..9; terrain 0 normal,1 mountaintop,2 crater,3 rotted woods,4 great hollow,5 noklateo; set = MapPatternSet row; event = the website's special-event key ('' for none)",
    }
    with open(a.out, "w", newline="\n") as f:
        f.write('{"meta":' + json.dumps(meta) + ',\n"patterns":[\n')
        f.write(",\n".join(json.dumps(c, separators=(",", ":")) for c in catalogue))
        f.write("\n]}\n")
    with open(a.sets_out, "w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["id", "weight", "patternCount", "chaosMatchWeight"])
        for s in sorted(sets, key=lambda r: r["id"]):
            w.writerow([s["id"], s["weight"], s["count"], s["chaos"]])
    print(f"ok: {len(catalogue)} patterns verified; wrote {a.out} and {a.sets_out}")


if __name__ == "__main__":
    main()
