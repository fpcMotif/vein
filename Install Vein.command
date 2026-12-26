#!/bin/bash
# Builds Vein on this Mac and puts Vein.app in ~/Applications and `vein` in ~/.cargo/bin.
set -e
cd "$(dirname "$0")"
# mbx (mr-boxington) keeps compiled crates for the next build. Its cargo has to come before the real one
export PATH="$HOME/Library/Application Support/mbx/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
xcode-select -p >/dev/null 2>&1 || { echo "Vein needs Apple's command line tools. Run: xcode-select --install"; exit 1; }
command -v cargo >/dev/null || { echo "Vein needs Rust. Get it from https://rustup.rs"; exit 1; }
cargo build --profile ship
app="$HOME/Applications/Vein.app"
mkdir -p "$app/Contents/MacOS" "$HOME/.cargo/bin"
if pgrep -xq vein; then
  echo "The new version is ready. Please quit Vein (Command-Q) to go on."
  while pgrep -xq vein; do sleep 1; done
fi
for to in "$app/Contents/MacOS/vein" "$HOME/.cargo/bin/vein"; do
  cp target/ship/vein "$to.new" && mv -f "$to.new" "$to"
done
cat > "$app/Contents/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>vein</string>
  <key>CFBundleIdentifier</key><string>dev.vein.browser</string>
  <key>CFBundleName</key><string>Vein</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
codesign --force --sign - "$app"
./tests/run.sh target/ship/vein || echo "Some checks failed. Please send the lines above."
open "$app"
