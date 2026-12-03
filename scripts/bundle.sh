#!/bin/sh
set -eu
if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  printf '%s\n' "Usage: $0 LIBRARY_TAG LIBRARY_COMMIT [LIBRARY_REPOSITORY]" >&2
  exit 2
fi
library_tag=$1
library_commit=$2
library_repository=${3:-https://github.com/phoxal/library.git}
studio_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
build_target=${CARGO_TARGET_DIR:-"$studio_root/target"}
profile=${PHOXAL_BUILD_PROFILE:-release}
case "$profile" in
  release) profile_dir=release ;;
  dev) profile_dir=debug ;;
  *) printf '%s\n' 'PHOXAL_BUILD_PROFILE must be release or dev' >&2; exit 1 ;;
esac
cargo build --manifest-path "$studio_root/Cargo.toml" --bin phoxal-studio --locked --profile "$profile" --target-dir "$build_target"
studio_version=$("$build_target/$profile_dir/phoxal-studio" --version)
studio_version=${studio_version#phoxal-studio }
release_version=${studio_version%%-*}
build_number=${PHOXAL_BUILD_NUMBER:-1}
case "$build_number" in
  *[!0-9]*|0) printf '%s\n' 'PHOXAL_BUILD_NUMBER must be a positive integer.' >&2; exit 2 ;;
esac
output="$build_target/$profile_dir/Phoxal.app"
bundle=$(mktemp -d "$build_target/$profile_dir/.phoxal-app.XXXXXX")
trap 'rm -rf "$bundle"' 0
mkdir -p "$bundle/Contents/MacOS"
cp "$build_target/$profile_dir/phoxal-studio" "$bundle/Contents/MacOS/phoxal-studio"
chmod 755 "$bundle/Contents/MacOS/phoxal-studio"
resources="$bundle/Contents/Resources"
if [ "$(uname -m)" = arm64 ]; then
  "$build_target/$profile_dir/phoxal-studio" bundle-linux-vm-tools "$bundle/Contents"
fi
assets="$studio_root/studio/assets"
iconset="$bundle/Phoxal.iconset"
mkdir -p "$resources" "$iconset"
mkdir -p "$resources/sdk"
sdk_source=$("$build_target/$profile_dir/phoxal-studio" sdk-source)
# Bundle the offline source catalog and portable SDK.
PHOXAL_LIBRARY_CACHE="$resources/.phoxal-release-library" \
  "$build_target/$profile_dir/phoxal-studio" library fetch --repository "$library_repository" \
    --tag "$library_tag" --commit "$library_commit" >/dev/null
rsync -a --delete --exclude target --exclude .git --exclude .github --exclude .gitignore \
  --exclude .cargo-ok --exclude .cargo_vcs_info.json --exclude .phoxal --exclude .DS_Store \
  "$sdk_source/" "$resources/sdk/"
cp "$assets/inter-OFL.txt" "$resources/Inter-OFL.txt"
cp "$assets/lucide/LICENSE" "$resources/Lucide-LICENSE.txt"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$assets/phoxal-icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$assets/phoxal-icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
if ! iconutil -c icns "$iconset" -o "$resources/Phoxal.icns"; then
  printf '%s\n' 'Icon conversion unavailable; using the macOS application icon.' >&2
fi
rm -rf "$iconset"
cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>phoxal-studio</string>
<key>CFBundleIdentifier</key><string>com.phoxal.studio</string>
<key>CFBundleName</key><string>Phoxal</string>
<key>CFBundleDisplayName</key><string>Phoxal</string>
<key>CFBundleIconFile</key><string>Phoxal.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$release_version</string>
<key>CFBundleVersion</key><string>$build_number</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Phoxal Studio finds and connects to Development Hosts on your local network.</string>
<key>NSBonjourServices</key><array><string>_phoxal._tcp</string></array>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
if [ ! -f "$resources/Phoxal.icns" ]; then
  /usr/libexec/PlistBuddy -c 'Delete :CFBundleIconFile' "$bundle/Contents/Info.plist"
fi
rm -rf "$output"
mv "$bundle" "$output"
printf '%s\n' "$output"
