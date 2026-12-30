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
launcher="$contents/Helpers/phoxal-vz-host"
runtime="$contents/Resources/linux-vm"
version=$("$studio" --version)
if [ "$version_tag" != "v${version#phoxal-studio }" ]; then
  printf '%s\n' "The bundle reports $version but the release tag is $version_tag." >&2
  exit 1
fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
unset PHOXAL_SDK_ROOT DYLD_LIBRARY_PATH DYLD_FALLBACK_LIBRARY_PATH
export PHOXAL_STATE_DIR="$scratch/state"
export PHOXAL_LIBRARY_CACHE="$scratch/library"
export PHOXAL_BUILD_CACHE="$scratch/build"

deployment_target=$(plutil -extract LSMinimumSystemVersion raw "$contents/Info.plist")
for code in "$studio" "$launcher"; do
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

# Run the starter in a separate folder with only the bundle's Library available.
# A catalog search alone cannot show whether the packaged parts fit the rover.
fixtures=$(CDPATH= cd -- "$(dirname -- "$0")/../studio/assets" && pwd)
cp -R "$fixtures/starter" "$scratch/room"
"$studio" run "$scratch/room/scenario.xml" --manual --steps 350 \
  --camera rover/camera/hardware/rgb --camera-output "$scratch/frame.png" > "$scratch/room.json"
test -s "$scratch/frame.png"
jq -e '
  .status == "finished" and .purpose == "manual" and .mode == "passive"
  and .host_transport == null and .host_faults == []
  and ([.actuation[].occurrence] | sort) == ["rover/left/axle", "rover/right/axle"]
  and all(.actuation[]; .target == null)
  and .camera_capture.validity == "Fresh"
' "$scratch/room.json" >/dev/null

position=0
for tool in "$launcher" "$runtime/phoxal-provision" "$runtime/phoxal-build"; do
  test -x "$tool"
  digest=$(shasum -a 256 "$tool")
  expected=$(jq -er ".sha256[$position]" "$runtime/tools.json")
  test "${digest%% *}" = "$expected"
  position=$((position + 1))
done

cat > "$scratch/component.xml" <<'XML'
<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Shape bundle check"/>
XML
test -r "$contents/Resources/licenses/boolmesh/LICENSE"
test -r "$contents/Resources/licenses/boolmesh/src/lib.rs"
cat > "$scratch/shape.json" <<'JSON'
{"solid":"ramp","action":{"op":"extrude","plane":"xz","direction":"symmetric","distance_m":0.08,
 "profile":{"kind":"polygon","points_m":[[0,0],[0.12,0],[0.12,0.04]]}}}
JSON
set -- geometry shape "$scratch/component.xml" --input "$scratch/shape.json"
"$studio" "$@" > "$scratch/preview.json"
token=$(jq -er 'select(.applied == false and .mass_kg > 0) | .review_token' "$scratch/preview.json")
"$studio" "$@" --accept "$token" > "$scratch/applied.json"
jq -e '.applied and (.mass_kg > 0)' "$scratch/applied.json" >/dev/null
"$studio" geometry inspect "$scratch/component.xml" --solid ramp > "$scratch/inspection.json"
jq -e '.solid | .collider == "surface" and .geometry.kind == "imported" and (.simulation.mass_kg - 0.192 | fabs < 0.000001) and (.simulation.inertia_kg_m2 | length == 6)' "$scratch/inspection.json" >/dev/null
printf '%s\n' "Verified $version_tag with Library $library_tag, the starter camera, the VM tool receipt and a saved physical ramp."
