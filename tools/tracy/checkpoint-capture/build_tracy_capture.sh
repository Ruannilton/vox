#!/usr/bin/env bash
set -euo pipefail

tracy_ref="${TRACY_REF:-v0.14.1}"
script_directory="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tracy_directory="$(dirname "$script_directory")"
repository_root="$(dirname "$(dirname "$tracy_directory")")"
patch_path="$script_directory/capture-checkpoint.patch"
output_binary="$tracy_directory/tracy-capture"
work_directory="${WORK_DIR:-$repository_root/target/tracy-src}"

if [ ! -d "$work_directory/.git" ]; then
  git clone --depth 1 --branch "$tracy_ref" https://github.com/wolfpld/tracy.git "$work_directory"
fi

git -C "$work_directory" checkout -- capture/src/capture.cpp
git -C "$work_directory" apply --check "$patch_path"
git -C "$work_directory" apply "$patch_path"

build_directory="$work_directory/capture/build-linux"
generator_args=()
if command -v ninja >/dev/null 2>&1; then
  generator_args=(-G Ninja)
fi

cmake -S "$work_directory/capture" -B "$build_directory" "${generator_args[@]}" -DCMAKE_BUILD_TYPE=Release
cmake --build "$build_directory" --config Release

built_binary="$build_directory/tracy-capture"
if [ ! -f "$built_binary" ]; then
  echo "Executavel nao encontrado em $built_binary" >&2
  exit 1
fi

cp -f "$built_binary" "$output_binary"
chmod +x "$output_binary"
echo "tracy-capture atualizado em $output_binary"
