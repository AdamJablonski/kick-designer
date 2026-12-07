#!/bin/bash
# make-dmg.sh <bundled dir> <output.dmg> <commit>: the installer disk image for the macOS bundles.
set -euo pipefail
src="$1"; out="$2"; commit="${3:-unknown}"
stage="$(mktemp -d)/Kick Lab"
mkdir -p "$stage"
cp -R "$src/Kick Lab.vst3" "$stage/"
# drag-and-drop targets (system-wide folder; Finder asks for the admin password)
ln -s "/Library/Audio/Plug-Ins/VST3" "$stage/VST3 folder (drag Kick Lab.vst3 here)"
# one-click install for the current user, no password
cat > "$stage/Install.command" <<'EOF'
#!/bin/bash
# Installs Kick Lab into ~/Library/Audio/Plug-Ins/VST3 and clears the download quarantine flag,
# which macOS puts on files from the internet and which blocks unsigned/un-notarized plugins.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
for kind in VST3; do
  ext=$(echo "$kind" | tr 'A-Z' 'a-z')
  dest="$HOME/Library/Audio/Plug-Ins/$kind"
  mkdir -p "$dest"
  rm -rf "$dest/Kick Lab.$ext"
  cp -R "$here/Kick Lab.$ext" "$dest/"
  xattr -dr com.apple.quarantine "$dest/Kick Lab.$ext" 2>/dev/null || true
  codesign --force --deep --sign - "$dest/Kick Lab.$ext" 2>/dev/null || true
  echo "installed $dest/Kick Lab.$ext"
done
echo
echo "Done. Rescan plugins in your DAW (VST3: ~/Library/Audio/Plug-Ins/VST3)."
EOF
chmod +x "$stage/Install.command"
cat > "$stage/README.txt" <<EOF
Kick Lab plugin (VST3, for Ableton Live and other VST3 hosts), build $commit

Easiest: double-click Install.command (Terminal opens, it copies the plugin to
  ~/Library/Audio/Plug-Ins/VST3 and clears the quarantine flag).
  If macOS says Install.command cannot be opened because it is from an unidentified developer:
  right-click it, choose Open, then Open.

By hand: drag "Kick Lab.vst3" onto the VST3 folder alias in this window (system-wide, asks for your
  password), or copy it to ~/Library/Audio/Plug-Ins/VST3 yourself, then in Terminal run:
  xattr -dr com.apple.quarantine "~/Library/Audio/Plug-Ins/VST3/Kick Lab.vst3"

The plugin is ad-hoc signed and not notarized, so Gatekeeper blocks it until the quarantine flag is
removed as above. Universal binary (Apple silicon and Intel). Licence: GPL-3.0-or-later.
EOF
hdiutil create -volname "Kick Lab" -srcfolder "$stage" -ov -format UDZO "$out"
echo "wrote $out"
