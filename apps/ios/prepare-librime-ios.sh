#!/usr/bin/env bash
# Cross-compile static librime 1.19.2 (BSD-3-Clause) and its non-copyleft
# dependencies for the iOS Simulator or device. Plugins are excluded.
set -euo pipefail

sdk="${1:-}"
case "$sdk" in
  iphonesimulator|iphoneos) ;;
  *) echo "Usage: $0 iphonesimulator|iphoneos" >&2; exit 2 ;;
esac

ROOT="$(cd "$(dirname "$0")" && pwd)"
DEST="$ROOT/vendor/librime-ios/$sdk"
CACHE="${CHIMEIN_RIME_IOS_CACHE:-$ROOT/build/librime-ios-cache}"
JOBS="$(sysctl -n hw.ncpu 2>/dev/null || echo 4)"
DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-18.0}"
PREFIX="$CACHE/$sdk/$DEPLOYMENT_TARGET/prefix"
# CMake 4 dropped compatibility with projects that still declare cmake_minimum_required < 3.5.
export CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}"
SDKROOT="$(xcrun --sdk "$sdk" --show-sdk-path)"

LIBRIME_VERSION="1.19.2"
LIBRIME_SHA="381c05af19b7693a52b5cb18e1180461ecc7a09b7ce64ea8b50707ce311672a6"
BOOST_VERSION="1.92.0"
BOOST_SHA="c4a3b310ddd2472416e091067166b0713be97c63f38c212c484ada022fd296ce"
YAML_SHA="fbe74bbdcee21d656715688706da3c8becfd946d92cd44705cc6098bb23b3a16"
LEVELDB_SHA="9a37f8a6174f09bd622bc723b55881dc541cd50747cbd08831c2a82d620f6d76"
MARISA_SHA="1063a27c789e75afa2ee6f1716cc6a5486631dcfcb7f4d56d6485d2462e566de"
OPENCC_SHA="ad4bcd8d87219a240a236d4a55c9decd2132a9436697d2882ead85c8939b0a99"

STAMP="$DEST/.stamp"
STAMP_VALUE="$LIBRIME_SHA $BOOST_SHA $YAML_SHA $LEVELDB_SHA $MARISA_SHA $OPENCC_SHA $DEPLOYMENT_TARGET"
needed=(librime.a libopencc.a libmarisa.a libleveldb.a libyaml-cpp.a libboost_regex.a)
if [[ -f "$STAMP" && "$(cat "$STAMP")" == "$STAMP_VALUE" ]]; then
  missing=0
  for lib in "${needed[@]}"; do
    [[ -f "$DEST/lib/$lib" ]] || missing=1
  done
  if [[ "$missing" == 0 ]]; then
    echo "Verified cached iOS librime ${LIBRIME_VERSION} at $DEST"
    exit 0
  fi
fi

mkdir -p "$CACHE/src" "$PREFIX" "$DEST/lib" "$DEST/include"
fetch() {
  local url="$1" dest="$2" sha="$3"
  if [[ -f "$dest" ]] && echo "${sha}  ${dest}" | shasum -a 256 -c - >/dev/null 2>&1; then
    return 0
  fi
  rm -f "$dest" "$dest.part"
  curl --fail --silent --show-error --location --retry 3 --output "$dest.part" "$url"
  echo "${sha}  ${dest}.part" | shasum -a 256 -c -
  mv "$dest.part" "$dest"
}

fetch "https://github.com/rime/librime/archive/refs/tags/${LIBRIME_VERSION}.tar.gz" \
  "$CACHE/src/librime-${LIBRIME_VERSION}.tar.gz" "$LIBRIME_SHA"
fetch "https://archives.boost.io/release/${BOOST_VERSION}/source/boost_1_92_0.tar.gz" \
  "$CACHE/src/boost_1_92_0.tar.gz" "$BOOST_SHA"
fetch "https://github.com/jbeder/yaml-cpp/archive/refs/tags/0.8.0.tar.gz" \
  "$CACHE/src/yaml-cpp-0.8.0.tar.gz" "$YAML_SHA"
fetch "https://github.com/google/leveldb/archive/refs/tags/1.23.tar.gz" \
  "$CACHE/src/leveldb-1.23.tar.gz" "$LEVELDB_SHA"
fetch "https://github.com/s-yata/marisa-trie/archive/refs/tags/v0.2.6.tar.gz" \
  "$CACHE/src/marisa-0.2.6.tar.gz" "$MARISA_SHA"
fetch "https://github.com/BYVoid/OpenCC/archive/refs/tags/ver.1.1.9.tar.gz" \
  "$CACHE/src/opencc-1.1.9.tar.gz" "$OPENCC_SHA"

unpack() {
  local archive="$1" dest="$2"
  rm -rf "$dest"
  mkdir -p "$dest"
  tar -xzf "$archive" -C "$dest" --strip-components 1
}

SRC="$CACHE/$sdk/src"
BUILD="$CACHE/$sdk/build"
rm -rf "$SRC" "$BUILD"
mkdir -p "$SRC" "$BUILD"
unpack "$CACHE/src/librime-${LIBRIME_VERSION}.tar.gz" "$SRC/librime"
unpack "$CACHE/src/boost_1_92_0.tar.gz" "$SRC/boost"
unpack "$CACHE/src/yaml-cpp-0.8.0.tar.gz" "$SRC/yaml-cpp"
unpack "$CACHE/src/leveldb-1.23.tar.gz" "$SRC/leveldb"
unpack "$CACHE/src/marisa-0.2.6.tar.gz" "$SRC/marisa"
unpack "$CACHE/src/opencc-1.1.9.tar.gz" "$SRC/opencc"

if [[ "$sdk" == iphonesimulator ]]; then
  MIN_FLAG="-mios-simulator-version-min=${DEPLOYMENT_TARGET}"
else
  MIN_FLAG="-miphoneos-version-min=${DEPLOYMENT_TARGET}"
fi
ARCH_FLAGS="-arch arm64 -isysroot ${SDKROOT} ${MIN_FLAG}"

if [[ -f "$PREFIX/lib/libboost_regex.a" ]]; then
  echo "Reusing cached Boost.Regex ${BOOST_VERSION} for ${sdk}"
else
  echo "Building Boost.Regex ${BOOST_VERSION} for ${sdk}"
  (
    cd "$SRC/boost"
    ./bootstrap.sh --with-libraries=regex --prefix="$PREFIX"
    ./b2 -j"$JOBS" -q -a \
      toolset=clang \
      target-os=iphone \
      architecture=arm \
      address-model=64 \
      link=static \
      runtime-link=static \
      threading=multi \
      variant=release \
      cxxflags="${ARCH_FLAGS} -fPIC" \
      cflags="${ARCH_FLAGS}" \
      linkflags="${ARCH_FLAGS}" \
      --layout=system \
      --with-regex \
      --prefix="$PREFIX" \
      install
  )
fi
[[ -f "$PREFIX/lib/libboost_regex.a" ]] || {
  echo "Boost.Regex static library was not installed" >&2
  exit 1
}

ios_cmake() {
  local source="$1" build="$2"
  shift 2
  cmake -S "$source" -B "$build" \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DCMAKE_SYSTEM_NAME=iOS \
    -DCMAKE_OSX_SYSROOT="$SDKROOT" \
    -DCMAKE_OSX_ARCHITECTURES=arm64 \
    -DCMAKE_OSX_DEPLOYMENT_TARGET="$DEPLOYMENT_TARGET" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$PREFIX" \
    -DCMAKE_PREFIX_PATH="$PREFIX" \
    -DCMAKE_FIND_ROOT_PATH="$PREFIX;$SDKROOT" \
    -DCMAKE_FIND_ROOT_PATH_MODE_PROGRAM=NEVER \
    -DCMAKE_FIND_ROOT_PATH_MODE_LIBRARY=BOTH \
    -DCMAKE_FIND_ROOT_PATH_MODE_INCLUDE=BOTH \
    -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=BOTH \
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DBUILD_SHARED_LIBS=OFF \
    "$@"
  cmake --build "$build" --config Release -j"$JOBS"
  cmake --install "$build" --config Release
}

# The pinned marisa-trie 0.2.6 release is autotools-only and ships no CMakeLists.
cat > "$SRC/marisa/CMakeLists.txt" <<'EOF'
cmake_minimum_required(VERSION 3.5)
project(marisa CXX)
include_directories(include lib)
add_library(marisa STATIC
  lib/marisa/trie.cc
  lib/marisa/agent.cc
  lib/marisa/grimoire/io/reader.cc
  lib/marisa/grimoire/io/writer.cc
  lib/marisa/grimoire/io/mapper.cc
  lib/marisa/grimoire/trie/louds-trie.cc
  lib/marisa/grimoire/trie/tail.cc
  lib/marisa/grimoire/vector/bit-vector.cc
  lib/marisa/keyset.cc
)
set_target_properties(marisa PROPERTIES POSITION_INDEPENDENT_CODE ON)
install(TARGETS marisa ARCHIVE DESTINATION lib)
install(DIRECTORY include/ DESTINATION include)
EOF

echo "Building yaml-cpp, LevelDB, marisa-trie, and OpenCC for ${sdk}"
if [[ ! -f "$PREFIX/lib/libyaml-cpp.a" ]]; then
  ios_cmake "$SRC/yaml-cpp" "$BUILD/yaml-cpp" \
    -DYAML_CPP_BUILD_CONTRIB=OFF \
    -DYAML_CPP_BUILD_TESTS=OFF \
    -DYAML_CPP_BUILD_TOOLS=OFF \
    -DYAML_BUILD_SHARED_LIBS=OFF
fi
if [[ ! -f "$PREFIX/lib/libleveldb.a" ]]; then
  ios_cmake "$SRC/leveldb" "$BUILD/leveldb" \
    -DLEVELDB_BUILD_TESTS=OFF \
    -DLEVELDB_BUILD_BENCHMARKS=OFF \
    -DHAVE_CRC32C=OFF \
    -DHAVE_SNAPPY=OFF \
    -DHAVE_TCMALLOC=OFF
fi
if [[ ! -f "$PREFIX/lib/libmarisa.a" ]]; then
  ios_cmake "$SRC/marisa" "$BUILD/marisa"
fi

# OpenCC 1.1.9 hardcodes the in-tree opencc_dict target. An iOS or simulator
# binary cannot run on the Mac (Killed: 9), and SDKROOT from this script would
# otherwise make a "host" configure target iPhone. Build a native Mac tool and
# point dictionary generation at that absolute path.
HOST_OPENCC="$CACHE/host-opencc"
HOST_DICT="$HOST_OPENCC/bin/opencc_dict"
if [[ ! -x "$HOST_DICT" ]]; then
  host_src="$CACHE/host-src/opencc"
  host_build="$CACHE/host-build/opencc"
  rm -rf "$host_src" "$host_build"
  mkdir -p "$CACHE/host-src" "$host_build" "$HOST_OPENCC/bin"
  unpack "$CACHE/src/opencc-1.1.9.tar.gz" "$host_src"
  mac_sdk="$(xcrun --sdk macosx --show-sdk-path)"
  env -u SDKROOT -u IPHONEOS_DEPLOYMENT_TARGET \
    cmake -S "$host_src" -B "$host_build" \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_OSX_SYSROOT="$mac_sdk" \
    -DCMAKE_OSX_ARCHITECTURES=arm64 \
    -DBUILD_SHARED_LIBS=OFF \
    -DENABLE_GTEST=OFF \
    -DENABLE_BENCHMARK=OFF \
    -DBUILD_DOCUMENTATION=OFF
  env -u SDKROOT -u IPHONEOS_DEPLOYMENT_TARGET \
    cmake --build "$host_build" --config Release -j"$JOBS" --target opencc_dict
  cp "$host_build/src/tools/opencc_dict" "$HOST_DICT"
  chmod +x "$HOST_DICT"
fi
[[ -x "$HOST_DICT" ]] || {
  echo "Native OpenCC dictionary tool was not built at $HOST_DICT" >&2
  exit 1
}
file "$HOST_DICT" | grep -q 'arm64' || {
  echo "Native OpenCC dictionary tool is not an arm64 Mach-O binary: $HOST_DICT" >&2
  file "$HOST_DICT" >&2
  exit 1
}
set +e
"$HOST_DICT" >/dev/null 2>&1
host_dict_status=$?
set -e
if [[ "$host_dict_status" -ge 128 ]]; then
  echo "Native OpenCC dictionary tool cannot run on this Mac (status $host_dict_status)" >&2
  file "$HOST_DICT" >&2
  exit 1
fi
python3 - "$SRC/opencc/data/CMakeLists.txt" "$HOST_DICT" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
tool = sys.argv[2]
text = path.read_text()
old = "set(OPENCC_DICT_BIN opencc_dict)"
copy = '"$<TARGET_FILE_DIR:${OPENCC_DICT_BIN}>"'
if old not in text:
    raise SystemExit(f"{path} no longer hardcodes the in-tree opencc_dict target")
if copy not in text:
    raise SystemExit(f"{path} no longer copies libopencc beside the dictionary tool")
text = text.replace(old, f'set(OPENCC_DICT_BIN "{tool}")', 1)
# TARGET_FILE_DIR requires a CMake target name, not the host tool path.
text = text.replace(copy, f'"{Path(tool).parent}"', 1)
path.write_text(text)
PY
# CMake treats Apple executables as bundles unless this is off, and OpenCC's
# install() rule has no BUNDLE DESTINATION.
ios_cmake "$SRC/opencc" "$BUILD/opencc" \
  -DCMAKE_MACOSX_BUNDLE=OFF \
  -DENABLE_GTEST=OFF \
  -DENABLE_BENCHMARK=OFF \
  -DBUILD_DOCUMENTATION=OFF

echo "Building librime ${LIBRIME_VERSION} for ${sdk}"
cmake -S "$SRC/librime" -B "$BUILD/librime" \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DCMAKE_SYSTEM_NAME=iOS \
  -DCMAKE_OSX_SYSROOT="$SDKROOT" \
  -DCMAKE_OSX_ARCHITECTURES=arm64 \
  -DCMAKE_OSX_DEPLOYMENT_TARGET="$DEPLOYMENT_TARGET" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$PREFIX" \
  -DCMAKE_PREFIX_PATH="$PREFIX" \
  -DCMAKE_FIND_ROOT_PATH="$PREFIX;$SDKROOT" \
  -DCMAKE_FIND_ROOT_PATH_MODE_PROGRAM=NEVER \
  -DCMAKE_FIND_ROOT_PATH_MODE_LIBRARY=BOTH \
  -DCMAKE_FIND_ROOT_PATH_MODE_INCLUDE=BOTH \
  -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=BOTH \
  -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
  -DBUILD_SHARED_LIBS=OFF \
  -DBUILD_STATIC=ON \
  -DBUILD_TEST=OFF \
  -DBUILD_DATA=OFF \
  -DBUILD_SAMPLE=OFF \
  -DBUILD_MERGED_PLUGINS=OFF \
  -DENABLE_EXTERNAL_PLUGINS=OFF \
  -DBoost_NO_BOOST_CMAKE=ON \
  -DBOOST_ROOT="$PREFIX" \
  -DBoost_INCLUDE_DIR="$PREFIX/include" \
  -DBoost_LIBRARY_DIR="$PREFIX/lib"
cmake --build "$BUILD/librime" --config Release -j"$JOBS" --target rime-static
cmake --install "$BUILD/librime" --config Release

rm -rf "$DEST/lib" "$DEST/include"
mkdir -p "$DEST/lib" "$DEST/include"
for lib in "${needed[@]}"; do
  if [[ -f "$PREFIX/lib/$lib" ]]; then
    cp "$PREFIX/lib/$lib" "$DEST/lib/$lib"
  elif [[ "$lib" == librime.a && -f "$BUILD/librime/lib/librime.a" ]]; then
    cp "$BUILD/librime/lib/librime.a" "$DEST/lib/librime.a"
  else
    echo "Missing $lib after iOS librime build" >&2
    ls -l "$PREFIX/lib" >&2 || true
    exit 1
  fi
done
cp "$SRC/librime/src/rime_api.h" "$DEST/include/rime_api.h"
printf '%s\n' "$STAMP_VALUE" > "$STAMP"
echo "Prepared iOS librime ${LIBRIME_VERSION} (BSD-3-Clause, no plugins) at $DEST"
