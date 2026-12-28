#!/usr/bin/env sh
set -eu

script_directory="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
cd "$script_directory"

compiler="${CXX:-c++}"
"$compiler" -std=c++17 -O2 \
  vox2vmesh.cpp \
  meshoptimizer/allocator.cpp \
  meshoptimizer/clusterizer.cpp \
  meshoptimizer/indexgenerator.cpp \
  meshoptimizer/simplifier.cpp \
  meshoptimizer/vcacheoptimizer.cpp \
  meshoptimizer/vfetchoptimizer.cpp \
  meshoptimizer/meshletutils.cpp \
  -Imeshoptimizer/ \
  -o vox2vmesh

if command -v odin >/dev/null 2>&1; then
  odin build vmesh_inspect.odin -file -out:vmesh_inspect
fi
