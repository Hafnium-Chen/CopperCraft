#!/usr/bin/env python3
"""Compare how many problems two versions of coppercraft-cli find on the same Altium projects.

Each version imports every project itself and runs pcb.drc and sch.erc on it. A kind of problem
that jumps between releases, or is not found at all any more, is a fault in the check or in the
import until someone explains it.
Prints counts only, never messages, so it can run on private boards.

  scripts/bench/check_counts.py --old <coppercraft-cli> --new <coppercraft-cli> [--jobs 2] [project.PrjPcb ...]

With no projects it takes those in ~/.cache/coppercraft-bench (scripts/bench/fetch.sh gets them).
Exits 1 when a count more than doubled and grew by at least 20, or fell from at least 20 to zero.
"""

import argparse
import concurrent.futures
import json
import pathlib
import subprocess
import sys
import tempfile


def counts(cli, project):
    """Problems by kind that `cli` finds on the Altium `project`."""
    with tempfile.TemporaryDirectory() as tmp:
        done = subprocess.run([cli, "convert", project, tmp], capture_output=True, text=True)
        made = sorted(pathlib.Path(tmp).rglob("*.ccprj"))
        if done.returncode or not made:
            return {"import failed": 1}
        out = {}
        for command, params in (("pcb.drc", '{"board": 0}'), ("sch.erc", "{}")):
            run = subprocess.run([cli, "do", command, params, "--open", made[0]], capture_output=True, text=True)
            try:
                result, _ = json.JSONDecoder().raw_decode(run.stdout[run.stdout.index("{"):])
            except ValueError:
                out[f"{command} failed"] = 1
                continue
            kinds = result.get("kinds")
            if kinds is None:
                kinds = {}
                for v in result.get("violations", []):
                    kinds[v["kind"]] = kinds.get(v["kind"], 0) + 1
            out.update({f"{command} {kind}": n for kind, n in kinds.items()})
        return out


def jumped(old, new):
    return new > 2 * old and new - old >= 20 or new == 0 and old >= 20


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--old", required=True)
    p.add_argument("--new", required=True)
    p.add_argument("--jobs", type=int, default=2)
    p.add_argument("projects", nargs="*")
    a = p.parse_args()
    projects = a.projects or sorted(str(f) for f in (pathlib.Path.home() / ".cache/coppercraft-bench").rglob("*.PrjPcb"))
    if not projects:
        sys.exit("no projects: run scripts/bench/fetch.sh, or name some .PrjPcb files")
    bad = 0
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        runs = [(f, pool.submit(counts, a.old, f), pool.submit(counts, a.new, f)) for f in projects]
        for n, (f, old, new) in enumerate(runs, 1):
            old, new = old.result(), new.result()
            print(f"\n| Project {n} ({pathlib.Path(f).stem if not a.projects else 'named'}) | Old | New | |\n|---|---:|---:|---|")
            for kind in sorted(old.keys() | new.keys()):
                x, y = old.get(kind, 0), new.get(kind, 0)
                if x != y:
                    bad += jumped(x, y)
                    print(f"| {kind} | {x:,} | {y:,} | {'LOOK' if jumped(x, y) else ''} |")
            sys.stdout.flush()
    print(f"\n{bad} counts jumped or fell to zero")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
