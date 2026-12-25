#!/usr/bin/env python3
"""Write the compact copy of stackups.json that the app carries (crates/coppercraft-engine/src/stackups.txt).

Run it after changing stackups.json. Left out: superseded stackups, and ones with a ply that has no
published thickness. A Dk the fab does not publish is filled in from DK and marked with `~`.
The format is described at the top of crates/coppercraft-engine/src/stackups.rs.
"""
import json, os, re

here = os.path.dirname(os.path.abspath(__file__))
data = json.load(open(os.path.join(here, "stackups.json")))
# JLCPCB's Dk for each glass style, for fabs that give none, and the pressed thickness (um) that
# weighs the plies of one prepreg. 106, 2113 and 2313 are taken as their nearest neighbour.
DK = {"core": 4.6, "7628": 4.4, "2116": 4.16, "3313": 4.1, "2313": 4.1, "2113": 4.1, "1080": 3.91, "106": 3.91}
PRESSED = {"7628": 210.4, "2116": 124.0, "3313": 99.4, "2313": 96.4, "2113": 99.4, "1080": 76.4, "106": 50.0}


def num(x):
    return f"{round(x, 3):g}" if x < 1000 else f"{round(x, 1):.1f}".rstrip("0").rstrip(".")


def dk(value, assumed=False):
    return num(value) + ("~" if assumed else "")


def glass(plies):
    out = []
    for p in plies:
        if out and out[-1][0] == p["style"]:
            out[-1][1] += p["count"]
        elif p["style"] in PRESSED:
            out.append([p["style"], p["count"]])
    return "+".join((f"{n}x" if n > 1 else "") + style for style, n in out)


def copper(t, oz):
    # The weight is left out when it is the thickness in ounces, to the nearest half.
    return f"c{num(t / 1000)}" + ("" if round(t / 17500) / 2 == oz else f"/{num(oz)}")


def rows(s, assumed):
    out = []
    for r in s["rows"]:
        if r["kind"] == "copper":
            out.append(copper(r["thickness"], r["oz"]))
            continue
        k = "k" if r["kind"] == "core" else "p"
        plies = r.get("plies") or []
        ply_sum = sum(p.get("thickness") or 0 for p in plies)
        styles = {p["style"] for p in plies}
        if len(styles) > 1 and all(p.get("thickness") for p in plies) and abs(ply_sum - r["thickness"]) <= 1000 and k == "p":
            merged = []
            for p in plies:
                if merged and merged[-1]["style"] == p["style"]:
                    merged[-1] = {**p, "count": merged[-1]["count"] + p["count"], "thickness": merged[-1]["thickness"] + p["thickness"]}
                else:
                    merged.append(p)
            out.append("+".join(f"p{num(p['thickness'] / 1000)}/{dk(p['dk'] or DK[p['style']], assumed or not p['dk'])}/{glass([p])}" for p in merged))
            continue
        d, guess = r["dk"], assumed
        if d is None and plies:
            weigh = [(p["count"] * PRESSED[p["style"]] if not p.get("thickness") else p["thickness"] / 1000, p["dk"] or DK[p["style"]]) for p in plies]
            d, guess = sum(w * x for w, x in weigh) / sum(w for w, _ in weigh), True
        elif d is None:
            d, guess = DK["core"], True
        out.append(f"{k}{num(r['thickness'] / 1000)}/{dk(round(d, 2), guess)}/{glass(plies)}".rstrip("/"))
    half = len(out) // 2
    # A build that is the same from both sides is written down to its middle row.
    mirror = [("p" + "+p".join(reversed(x[1:].split("+p")))) if "+p" in x else x for x in out]
    if out[half + 1:] == mirror[:half][::-1]:
        return " ".join(out[: half + 1]) + " ="
    return " ".join(out)


def name(s):
    m = re.match(r"(\d+)-layer ([\d.]+) mm, (\S+) oz, (\d+) % inner copper(.*)", s["name"]) if s["fab"] == "pcbway" else None
    return f"{m[1]}L {m[2]} mm, {m[3]} oz, {m[4]} % copper{m[5]}" if m else s["name"]


# Presets of older versions that no published page confirms: kept, and marked, because scripts name them.
UNSOURCED = {
    "": ["unsourced", "generic-4l-1.6", "Generic 4-layer 1.6mm", "1600", "c35 p200/4.4~ c35 k1060/4.6~ =", "", "", "not one fab's, and no published source: typical FR-4 values"],
    "jlcpcb": ["unsourced", "jlc-2l-1.6", "JLC 2-layer 1.6mm", "1600", "c35 k1530/4.6~ =", "/3.8", "", "JLCPCB publishes no 2-layer table, so there is no source: a 1.6 mm FR-4 core at the Dk JLCPCB gives its other cores"],
}


out = [f"read\t{data['read']}"]
notes, links = [], []
def index(seq, x):
    if x not in seq:
        seq.append(x)
    return str(seq.index(x))


def unsourced(fab):
    row = UNSOURCED[fab]
    body.append("\t".join(row[:-1] + [index(notes, row[-1])]))


body = []
for p in data["portable"]:
    made = [f"{e['stackup']}/{num(max(abs(d) for d in e['ply_difference_pct']))}" for e in p["evidence"] if e["match"]]
    body.append("\t".join(["any", p["id"], p["name"], num(p["thickness"] / 1000), rows(p, True), p["purpose"], p["impedance_note"], " ".join(made)]))
unsourced("")
skipped = 0
for fid, f in data["fabs"].items():
    mine = [s for s in data["stackups"] if s["fab"] == fid and not s.get("superseded")]
    whole = [s for s in mine if all(r["thickness"] for r in s["rows"])]
    skipped += len(mine) - len(whole)
    if not whole:
        continue
    body.append("\t".join(["fab", f["name"], f["note"] or ""]))
    for s in whole:
        mask = s["mask"] or {}
        m = f"{num(mask['over_copper'] / 1000)}/{num(mask.get('dk') or 0)}" if mask.get("over_copper") else ""
        total = (s["stated_total"] or {}).get("thickness")
        note = "; ".join(s["notes"] + (["the page says %s mm in all" % num(total / 1e6)] if total and s["check"] not in ("ok", "incomplete") else []))
        body.append("\t".join([s["status"] or "standard", s["id"], name(s), num(s["thickness"] / 1000), rows(s, False), m, index(links, s["source"]), index(notes, note) if note else ""]).rstrip("\t"))
    if fid in UNSOURCED:
        unsourced(fid)
out += [f"link\t{x}" for x in links] + [f"note\t{x}" for x in notes] + body
path = os.path.join(here, "../../crates/coppercraft-engine/src/stackups.txt")
with open(path, "w") as w:
    w.write("\n".join(out) + "\n")
print(f"{len(body)} lines, {os.path.getsize(path)} bytes, {skipped} left out without a published thickness")
