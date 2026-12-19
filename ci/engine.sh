#!/usr/bin/env bash
# Build the exact source revision recorded in engine.lock in a clean CI checkout.
set -euo pipefail
sha=$(tr -d '[:space:]' <ci/engine.lock)
[[ "$sha" =~ ^[0-9a-f]{40}$ ]]
test "$(git -C engine-checkout rev-parse HEAD)" = "$sha"
test "$(git -C engine-checkout/src/ncnn rev-parse HEAD)" = 3c87e84f0cfe95f143bff14810a0deca4cbc90a9
if git -C engine-checkout submodule status --recursive | grep -E '^[-+U]'; then
  echo "Unexpected submodule revision" >&2
  exit 1
fi
out="$PWD/engine-install"
export CFLAGS="-ffile-prefix-map=$PWD=."
extra=()
if [[ "$RUNNER_OS" == Windows ]]; then
  export CFLAGS="-ffile-prefix-map=$(cygpath -am "$PWD")=."
  extra+=(-DCMAKE_EXE_LINKER_FLAGS=-static "-DOpenMP_gomp_LIBRARY=$(gcc -print-file-name=libgomp.a)")
else
  export MACOSX_DEPLOYMENT_TARGET=13.0
  curl -fLsS --retry 4 -o omp.tar.xz https://github.com/llvm/llvm-project/releases/download/llvmorg-11.0.0/openmp-11.0.0.src.tar.xz
  curl -fLsS --retry 4 -o vk.tar https://github.com/KhronosGroup/MoltenVK/releases/download/v1.4.2/MoltenVK-macos.tar
  echo '2d704df8ca67b77d6d94ebf79621b0f773d5648963dd19e0f78efef4404b684c  omp.tar.xz' | shasum -a 256 -c -
  echo 'f95765a6229cb7b915990a2890ce12ebe36a730b021545d3d52ae69ce4c4024e  vk.tar' | shasum -a 256 -c -
  tar -xf omp.tar.xz
  tar -xf vk.tar
  sed -i '' -e '/.size __kmp_unnamed_critical_addr/d' \
    -e 's/__kmp_unnamed_critical_addr/___kmp_unnamed_critical_addr/g' \
    openmp-11.0.0.src/runtime/src/z_Linux_asm.S
  cmake -S openmp-11.0.0.src -B openmp-build -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DCMAKE_INSTALL_PREFIX="$PWD/openmp" -DLIBOMP_ENABLE_SHARED=OFF \
    -DLIBOMP_OMPT_SUPPORT=OFF -DLIBOMP_USE_HWLOC=OFF
  cmake --build openmp-build --target install --parallel 4
  vk="$PWD/MoltenVK/MoltenVK/static/MoltenVK.xcframework/macos-arm64_x86_64/libMoltenVK.a"
  test -f "$vk"
  extra+=(-DCMAKE_SYSTEM_NAME=Darwin -DCMAKE_SYSTEM_PROCESSOR=arm64 -DCMAKE_OSX_ARCHITECTURES=arm64
    "-DOpenMP_C_FLAGS=-Xclang -fopenmp -I$PWD/openmp/include"
    "-DOpenMP_CXX_FLAGS=-Xclang -fopenmp -I$PWD/openmp/include"
    -DOpenMP_C_LIB_NAMES=libomp -DOpenMP_CXX_LIB_NAMES=libomp
    "-DOpenMP_libomp_LIBRARY=$PWD/openmp/lib/libomp.a" "-DVulkan_LIBRARY=$vk")
fi
export CXXFLAGS="$CFLAGS"
cmake -S engine-checkout/src -B engine-build -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_BINDIR=bin "${extra[@]}"
cmake --build engine-build --config Release --parallel 4
cmake --install engine-build --prefix "$out" --strip
if [[ "$RUNNER_OS" == macOS ]]; then
  licenses="$out/share/licenses/h3-ncnn-vulkan"
  cp openmp-11.0.0.src/LICENSE.txt "$licenses/llvm-openmp-LICENSE.txt"
  cp MoltenVK/LICENSE "$licenses/MoltenVK-LICENSE.txt"
  lipo "$out/bin/h3-ncnn-vulkan" -verify_arch arm64
fi
printf '%s\n' "$sha" > "$out/REVISION"
