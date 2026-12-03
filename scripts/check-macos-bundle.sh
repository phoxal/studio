#!/bin/sh
set -eu

if [ "$#" -ne 4 ]; then
  printf '%s\n' 'Usage: check-macos-bundle.sh APP VERSION_TAG LIBRARY_TAG LIBRARY_COMMIT' >&2
  exit 2
fi
app=$(CDPATH= cd -- "$1" && pwd)
version_tag=$2
library_tag=$3
library_commit=$4
contents="$app/Contents"
studio="$contents/MacOS/phoxal-studio"
worker="$contents/MacOS/phoxal-step-import"
launcher="$contents/Helpers/phoxal-vz-host"
runtime="$contents/Resources/linux-vm"
version=$("$studio" --version)
if [ "$version_tag" != "v${version#phoxal-studio }" ]; then
  printf '%s\n' "The bundle reports $version but the release tag is $version_tag." >&2
  exit 1
fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
unset PHOXAL_STEP_IMPORTER PHOXAL_SDK_ROOT DYLD_LIBRARY_PATH DYLD_FALLBACK_LIBRARY_PATH
export PHOXAL_STATE_DIR="$scratch/state"
export PHOXAL_LIBRARY_CACHE="$scratch/library"
export PHOXAL_BUILD_CACHE="$scratch/build"

deployment_target=$(plutil -extract LSMinimumSystemVersion raw "$contents/Info.plist")
for code in "$studio" "$worker" "$launcher" "$contents/Frameworks/"*.dylib; do
  if [ -L "$code" ]; then
    target=$(readlink "$code")
    case "$target" in
      */*) printf '%s\n' "Unexpected library link in the bundle: $code -> $target" >&2; exit 1 ;;
    esac
    test -f "$contents/Frameworks/$target"
    continue
  fi
  test "$(lipo -archs "$code")" = arm64
  minimum=$(vtool -show-build "$code" | awk '$1 == "minos" {print $2}')
  if [ "$minimum" != "$deployment_target" ]; then
    printf '%s\n' "$code targets macOS $minimum, but the app declares macOS $deployment_target." >&2
    exit 1
  fi
  otool -L "$code" | awk 'NR > 1 {print $1}' > "$scratch/links"
  while IFS= read -r dependency; do
    case "$dependency" in
      /usr/lib/*|/System/Library/*) ;;
      @rpath/*.dylib) test -f "$contents/Frameworks/${dependency#@rpath/}" ;;
      *) printf '%s\n' "$code links outside the app bundle: $dependency" >&2; exit 1 ;;
    esac
  done < "$scratch/links"
done

test -r "$contents/Resources/sdk/Cargo.toml"
test -r "$contents/Resources/sdk/macros/Cargo.toml"
"$studio" library search --builtin > "$scratch/catalog.json"
jq -e --arg release "$library_tag" --arg commit "$library_commit" \
  '.catalog.release == $release and .catalog.commit == $commit and (.definitions | length > 0)' \
  "$scratch/catalog.json" >/dev/null

position=0
for tool in "$launcher" "$runtime/phoxal-provision" "$runtime/phoxal-build"; do
  test -x "$tool"
  digest=$(shasum -a 256 "$tool")
  expected=$(jq -er ".sha256[$position]" "$runtime/tools.json")
  test "${digest%% *}" = "$expected"
  position=$((position + 1))
done

cat > "$scratch/component.xml" <<'XML'
<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="CAD bundle check">
  <solid id="plate" geometry="cad">
    <cad><box id="stock" size="0.05 0.04 0.008"/></cad>
  </solid>
  <primary body="plate"/>
</component>
XML
"$studio" cad export "$scratch/component.xml" --solid plate --output "$scratch/plate.step" >/dev/null
test -s "$scratch/plate.step"
/usr/bin/grep -Fq 'ISO-10303-21;' "$scratch/plate.step"
printf '%s\n' "Verified $version_tag with Library $library_tag, the VM tool receipt and CAD export."
