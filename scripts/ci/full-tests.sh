#!/usr/bin/env bash
# Every test of every package, on a CI runner. It first installs the programs that some tests check our
# files with, because those tests pass without checking anything when their program is missing:
# KiCad 10 opens the exported projects, gerbonara reads the Gerbers, openpyxl reads the spreadsheets,
# and the virtual display lets the app open its window.
set -euo pipefail
cd "$(dirname "$0")/../.."
apt=(apt-get); root=(); test "$(id -u)" -eq 0 || { apt=(sudo apt-get); root=(sudo); }
# Ubuntu's own KiCad is older than the files we write, so it comes from the KiCad team's archive.
# shellcheck source=/dev/null
release=$(. /etc/os-release && echo "$VERSION_CODENAME")
"${root[@]}" install -Dm644 scripts/ci/kicad-ppa.asc /etc/apt/keyrings/kicad.asc
echo "deb [signed-by=/etc/apt/keyrings/kicad.asc] https://ppa.launchpadcontent.net/kicad/kicad-10.0-releases/ubuntu $release main" |
  "${root[@]}" tee /etc/apt/sources.list.d/kicad.list >/dev/null
"${apt[@]}" update -qq
"${apt[@]}" install -y -qq --no-install-recommends xvfb xauth mesa-vulkan-drivers kicad python3-venv >/dev/null
python3 -m venv "$HOME/test-readers"
"$HOME/test-readers/bin/pip" install --quiet gerbonara==1.6.3 openpyxl==3.1.5
export PATH="$HOME/test-readers/bin:$PATH"
echo "KiCad $(kicad-cli --version)"
python3 -c 'import gerbonara, openpyxl'

exec scripts/ci/cargo-retry.sh xvfb-run -a cargo test --locked --workspace --no-fail-fast
