#!/bin/sh
set -eu

if [ "$#" -ne 2 ]; then
  printf '%s\n' 'Usage: bundle-cad.sh APP_CONTENTS BUILD_DIRECTORY' >&2
  exit 2
fi
contents=$1
build_root=$2
studio_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
occt_version=7.9.3
rapidjson_revision=f54b0e47a08782a6131cc3d60f94d038fa6e0a51
occt_url=https://codeload.github.com/Open-Cascade-SAS/OCCT/tar.gz/refs/tags/V7_9_3
rapidjson_url=https://codeload.github.com/Tencent/rapidjson/tar.gz/$rapidjson_revision
occt_checksum=5ecf094ec6b12d5413dfb851d8c3590c354058aee556e32e408bdfbf8c357d57
rapidjson_checksum=4a76453d36770c9628d7d175a2e9baccbfbd2169ced44f0cb72e86c5f5f2f7cd
toolkits='TKDESTEP TKDEGLTF TKRWMesh TKMesh TKXSBase TKXCAF TKLCAF TKCDF TKBO TKTopAlgo TKBRep TKGeomAlgo TKGeomBase TKG3d TKMath TKernel TKPrim TKFillet TKOffset'
build_key=$(printf '%s\n' "$occt_checksum" "$rapidjson_checksum" "${MACOSX_DEPLOYMENT_TARGET:?}" "$toolkits" | shasum -a 256)
build_key=${build_key%% *}
work="$build_root/$build_key"
mkdir -p "$work"
work=$(CDPATH= cd -- "$work" && pwd -P)
scratch=$(mktemp -d "$work/.download.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

fetch_source() {
  name=$1
  url=$2
  expected=$3
  archive="$work/$name.tar.gz"
  if [ ! -f "$archive" ]; then
    curl -fsSL --retry 3 "$url" -o "$scratch/$name.tar.gz"
    printf '%s  %s\n' "$expected" "$scratch/$name.tar.gz" | shasum -a 256 -c
    mv "$scratch/$name.tar.gz" "$archive"
  fi
  printf '%s  %s\n' "$expected" "$archive" | shasum -a 256 -c
  if [ ! -d "$work/$name" ]; then
    mkdir "$scratch/$name"
    tar -xzf "$archive" -C "$scratch/$name" --strip-components=1
    mv "$scratch/$name" "$work/$name"
  fi
}

fetch_source occt "$occt_url" "$occt_checksum"
fetch_source rapidjson "$rapidjson_url" "$rapidjson_checksum"
set -- -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 \
  "-DCMAKE_OSX_DEPLOYMENT_TARGET=$MACOSX_DEPLOYMENT_TARGET" -DBUILD_LIBRARY_TYPE=Shared \
  -DINSTALL_NAME_DIR=@rpath -DUSE_FREETYPE=OFF -DUSE_TK=OFF -DUSE_RAPIDJSON=ON
for module in FoundationClasses ModelingData ModelingAlgorithms Visualization ApplicationFramework DataExchange DETools Draw; do
  set -- "$@" "-DBUILD_MODULE_$module=OFF"
done
prefix="$work/prefix"
cmake -G Ninja -S "$work/occt" -B "$work/occt-build" "$@" \
  "-DCMAKE_INSTALL_PREFIX=$prefix" "-DBUILD_ADDITIONAL_TOOLKITS=$toolkits" \
  "-D3RDPARTY_RAPIDJSON_INCLUDE_DIR=$work/rapidjson/include"
cmake --build "$work/occt-build"
cmake --install "$work/occt-build"

frameworks="$contents/Frameworks"
resources="$contents/Resources"
mkdir -p "$frameworks" "$resources/licenses"
cp -P "$prefix/lib/"*."$occt_version".dylib "$prefix/lib/"*."${occt_version%.*}".dylib "$frameworks/"
set --
for toolkit in $toolkits; do
  set -- "$@" "-l$toolkit"
done
c++ -arch arm64 -std=c++17 -O2 -Wall -Wextra -Werror \
  -isystem "$prefix/include/opencascade" -L "$prefix/lib" \
  -Wl,-rpath,@executable_path/../Frameworks \
  "$studio_root/crates/geometry/native/step_import.cc" "$@" \
  -o "$contents/MacOS/phoxal-step-import"
cp "$work/occt/LICENSE_LGPL_21.txt" "$resources/licenses/Open-Cascade-LGPL-2.1.txt"
cp "$work/occt/OCCT_LGPL_EXCEPTION.txt" "$resources/licenses/Open-Cascade-exception.txt"
cp "$work/rapidjson/license.txt" "$resources/licenses/RapidJSON.txt"
printf '%s\n' "Open Cascade Technology $occt_version" "$occt_url" \
  "SHA-256 $occt_checksum" "RapidJSON $rapidjson_revision" "$rapidjson_url" \
  "SHA-256 $rapidjson_checksum" > "$resources/licenses/CAD-sources.txt"
