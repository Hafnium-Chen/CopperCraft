#!/bin/zsh
# Fetch the benchmark boards listed in docs/benchmarks.md into a cache outside the repo.
#   scripts/bench/fetch.sh [name ...]      (default: all; cache: $COPPERCRAFT_BENCH or ~/.cache/coppercraft-bench)
# Each board is a shallow, blobless fetch of its pinned commit with only its Altium project folder
# checked out, less its generated Project Outputs. Nothing fetched here may be committed to this repo.
set -e
cache=${COPPERCRAFT_BENCH:-$HOME/.cache/coppercraft-bench}
# name | repository | commit | folder to check out
boards=(
  "afc-v3|https://github.com/lnls-dig/afc-hw|8946039f1b7c5e5a9324316df3dfafda3a873482|circuit_board"
  "afc-v4-dune|https://github.com/uob-hep-cad/DUNE-Variant-AMC-FMC-Carrier-AFC|183a8efeef0109269c56410594a01636b5fbf63c|circuit_board"
  "limesdr-pcie|https://github.com/myriadrf/LimeSDR-PCIe|b0b70191b52c477b37b69770c12d45d5bb7047e3|hardware/1v3/EDA"
  "limesdr-qpcie|https://github.com/myriadrf/LimeSDR-QPCIe|b956ed9b38742895941aad578ae080a9f8116a9d|hardware/1v2"
  "limesdr-usb|https://github.com/myriadrf/LimeSDR-USB|c6ea7cea27b90e94625b8e49b71ee2a10a5345bb|hardware/plug/1v4"
)
# A folder this script made holds this marker; any other folder in the way is left alone.
marker=.git/coppercraft-bench
mkdir -p $cache
for b in $boards; do
  IFS='|' read name url sha dir <<< $b
  (( $# )) && (( ! ${@[(Ie)$name]} )) && continue
  d=$cache/$name
  # A checkout from before the marker existed is adopted if it is a clone of this board's repository.
  [[ -d $d/.git && ! -e $d/$marker && $(git -C $d remote get-url origin 2>/dev/null) == $url ]] && touch $d/$marker
  if [[ -e $d && ! -e $d/$marker ]]; then
    echo "$name: $d exists but was not made by this script; move it away or set COPPERCRAFT_BENCH to another folder" >&2
    exit 1
  fi
  if [[ -e $d/$marker && $(git -C $d rev-parse HEAD 2>/dev/null) == $sha ]]; then echo "$name: already at ${sha[1,8]}"; continue; fi
  # Fetch into a staging folder and swap it in only once it is complete.
  s=$cache/.staging-$name
  [[ -e $s ]] && { [[ -e $s/$marker ]] || { echo "$name: $s is not a staging folder of this script; remove it by hand" >&2; exit 1 }; rm -rf $s }
  git init -q $s && touch $s/$marker
  git -C $s remote add origin $url
  git -C $s fetch -q --depth 1 --filter=blob:none origin $sha
  # The project folder without Altium's generated outputs (Gerbers, PDFs, ASCII copies).
  git -C $s sparse-checkout set --no-cone "/$dir/" "!/$dir/Project Outputs*/" "!/$dir/**/Project Outputs*/"
  git -C $s -c advice.detachedHead=false checkout -q FETCH_HEAD
  [[ -e $d ]] && rm -rf $d  # only a folder holding our marker gets here
  mv $s $d
  echo "$name: $(du -sh $d | cut -f1) at ${sha[1,8]}, project in $d/$dir"
done
