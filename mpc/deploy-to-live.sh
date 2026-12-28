#!/bin/bash
# Put the newest Kick Lab on an MPC whose internal drive is mounted on this Mac.
#
#   bash deploy-to-live.sh                 the newest published build (main)
#   bash deploy-to-live.sh kick-lab.zip    a zip you already have
#   DRIVE=/Volumes/Other bash deploy-to-live.sh
#
# Only "VST2 Plugins/Kick Lab - VST - Kick Lab" is replaced. The download and the copy it replaces
# are kept next to this script (the download as kick-lab-mpc.zip, the old copies in backups/).
set -euo pipefail

URL="https://github.com/AdamJablonski/kick-designer/releases/download/mpc-latest/kick-lab-mpc.zip"
DRIVE="${DRIVE:-/Volumes/NVMe}"
HERE="$(cd "$(dirname "$0")" && pwd)"
BACKUPS="${BACKUPS:-$HERE/backups}"
NAME="Kick Lab - VST - Kick Lab"

die() { echo "error: $*" >&2; exit 1; }
step() { echo; echo "[$(date +%H:%M:%S)] step $1 of 6: $2"; }
# file by file, with a count, so a slow drive is not a silent one; no ._ side files or Mac attributes
copy() {
  local from="$1" to="$2" total done=0 f x=""
  [ "$(uname)" = Darwin ] && x="-X"
  total=$(find "$from" -type f ! -name '._*' | wc -l | tr -d ' ')
  while IFS= read -r f; do
    mkdir -p "$to/$(dirname "$f")"
    COPYFILE_DISABLE=1 cp $x "$from/$f" "$to/$f"
    done=$((done + 1))
    if [ $((done % 25)) -eq 0 ] || [ "$done" -eq "$total" ]; then printf '\r  %s of %s files' "$done" "$total"; fi
  done < <(cd "$from" && find . -type f ! -name '._*')
  echo
}

step 1 "looking for the MPC drive at $DRIVE"
[ -d "$DRIVE" ] || die "$DRIVE is not mounted. Connect the MPC so its drive shows in Finder, then run this again."
[ -w "$DRIVE" ] || die "$DRIVE is read-only."

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

zip="${1:-}"
if [ -z "$zip" ]; then
  step 2 "downloading the newest build (about 7 MB)"
  zip="$HERE/kick-lab-mpc.zip"
  curl -fL --retry 3 --progress-bar -o "$tmp/download.zip" "$URL" || die "could not download $URL"
  mv "$tmp/download.zip" "$zip"
else
  step 2 "using $zip"
fi
[ -f "$zip" ] || die "no such file: $zip"
step 3 "unpacking and checking the build"
unzip -q "$zip" -d "$tmp/unzipped" || die "that is not a zip I can open: $zip"
src="$tmp/unzipped/$NAME"
[ -f "$src/plugin.json" ] && [ -f "$src/VST/kick-lab-arm64.so" ] || die "the zip holds no Kick Lab for MPC hardware"
build="$(cat "$tmp/unzipped/BUILD.txt" 2>/dev/null || echo "not recorded")"

plugins="$DRIVE/VST2 Plugins"
dest="$plugins/$NAME"
mkdir -p "$plugins"
# The MPC's network share refuses to rename folders and to delete the "._" files macOS leaves there,
# so the new copy is written over the old one and no failed delete stops the run.
rm -rf "$DRIVE/.kick-lab-new" "$DRIVE/.kick-lab-old" 2>/dev/null || true # from an earlier version

# every file of $1 is in $2, byte for byte
holds() {
  local f
  while IFS= read -r f; do
    cmp -s "$1/$f" "$2/$f" || return 1
  done < <(cd "$1" && find . -type f ! -name '._*' ! -name .DS_Store)
}

backup=""
if [ -d "$dest" ]; then
  step 4 "saving the copy now on the drive to the Mac"
  backup="$BACKUPS/$(date +%Y-%m-%d-%H%M%S)"
  mkdir -p "$backup"
  copy "$dest" "$backup/$NAME"
  holds "$dest" "$backup/$NAME" || die "the saved copy differs from the drive; nothing was changed"
  echo "  saved in $backup"
else
  step 4 "nothing to back up: no earlier copy on the drive"
fi

unfinished() {
  echo >&2
  echo "THE COPY ON THE DRIVE IS INCOMPLETE. Run this again before restarting the MPC." >&2
  [ -n "$backup" ] && echo "The previous copy is in: $backup/$NAME" >&2
}
trap 'unfinished; rm -rf "$tmp"' EXIT

step 5 "copying build $build to the drive (the slowest step, a few minutes over the network)"
copy "$src" "$dest"
# files the new build no longer has
while IFS= read -r f; do
  [ -e "$src/$f" ] || rm -f "$dest/$f" 2>/dev/null || echo "  could not delete an old file: $f"
done < <(cd "$dest" && find . -type f ! -name '._*' ! -name .DS_Store)

step 6 "checking the copy on the drive"
holds "$src" "$dest" || die "the copy on the drive differs from the download"
trap 'rm -rf "$tmp"' EXIT
sync

echo
echo "FINISHED: build $build is on the MPC."
echo "Now eject the drive and restart the MPC so it loads the new copy."
