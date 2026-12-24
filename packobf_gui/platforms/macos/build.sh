#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "Usage: $0 [debug|release|test] [x86_64|arm64|x86_64-apple-darwin|aarch64-apple-darwin]" >&2
    exit 2
}

if [[ "$(uname -s)" != Darwin ]]; then
    echo "Build PackOBF for macOS on a Mac." >&2
    exit 1
fi

if (( $# > 2 )); then
    usage
fi

mode="${1:-debug}"
case "$mode" in
    debug|test) profile=dev; configuration=debug; swift_optimization=-g ;;
    release) profile=release; configuration=release; swift_optimization=-O ;;
    *) usage ;;
esac

host_rust_target="$(rustc -vV | sed -n 's/^host: //p')"
target_arg="${2:-$host_rust_target}"
case "$target_arg" in
    aarch64-apple-darwin|aarch64|arm64)
        rust_target=aarch64-apple-darwin
        swift_arch=arm64
        ;;
    x86_64-apple-darwin|x86_64)
        rust_target=x86_64-apple-darwin
        swift_arch=x86_64
        ;;
    *)
        echo "Unsupported macOS target: $target_arg" >&2
        usage
        ;;
esac

if [[ "$mode" == test && "$rust_target" != "$host_rust_target" ]]; then
    echo "Cannot run tests for $rust_target on host $host_rust_target." >&2
    exit 1
fi

platform_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
gui_dir="$(cd "$platform_dir/../.." && pwd)"
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
    if [[ "$CARGO_TARGET_DIR" = /* ]]; then
        rust_dir="$CARGO_TARGET_DIR"
    else
        rust_dir="$PWD/$CARGO_TARGET_DIR"
    fi
else
    rust_dir="$gui_dir/target/macos-rust"
fi
cd "$gui_dir"

macos_deployment_target=15.0
rust_deployment_target="${MACOSX_DEPLOYMENT_TARGET:-$macos_deployment_target}"
build_dir="$gui_dir/target/macos/$swift_arch/$configuration"
app="$build_dir/PackOBF.app"
frameworks="$app/Contents/Frameworks"
dylib=libpackobf_gui.dylib
cargo_args=(--locked --features ffi --target "$rust_target" --target-dir "$rust_dir")

MACOSX_DEPLOYMENT_TARGET="$rust_deployment_target" cargo rustc "${cargo_args[@]}" \
    --lib --profile "$profile" --crate-type cdylib -- \
    -C "link-arg=-Wl,-install_name,@rpath/$dylib"

mkdir -p "$app/Contents/MacOS" "$frameworks"
cp "$rust_dir/$rust_target/$configuration/$dylib" "$frameworks/$dylib"
cp "$platform_dir/Info.plist" "$app/Contents/Info.plist"
package_version="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' "$gui_dir/Cargo.toml")"
/usr/libexec/PlistBuddy -c "Add CFBundleShortVersionString string ${package_version%%-*}" \
    -c "Add CFBundleVersion string ${package_version%%-*}" "$app/Contents/Info.plist"

sdk_path="$(xcrun --show-sdk-path)"
swift_args=(
    -swift-version 6
    -sdk "$sdk_path"
    -target "$swift_arch-apple-macosx$macos_deployment_target"
    -module-cache-path "$build_dir/swift-module-cache"
    -import-objc-header "$gui_dir/include/packobf_gui.h"
    -L "$frameworks" -lpackobf_gui
)
MACOSX_DEPLOYMENT_TARGET="$macos_deployment_target" xcrun swiftc "${swift_args[@]}" \
    "$swift_optimization" -module-name PackOBF \
    -Xlinker -rpath -Xlinker '@executable_path/../Frameworks' \
    "$platform_dir"/Sources/*.swift -o "$app/Contents/MacOS/PackOBF"

for binary in "$frameworks/$dylib" "$app/Contents/MacOS/PackOBF"; do
    actual_arch="$(lipo -archs "$binary")"
    if [[ "$actual_arch" != "$swift_arch" ]]; then
        echo "Architecture mismatch for $binary: expected $swift_arch, got $actual_arch" >&2
        exit 1
    fi
done

codesign --force --sign - "$frameworks/$dylib"
codesign --force --sign - "$app"
echo "Built $app ($swift_arch)"

if [[ "$mode" == test ]]; then
    MACOSX_DEPLOYMENT_TARGET="$rust_deployment_target" cargo test "${cargo_args[@]}"
    MACOSX_DEPLOYMENT_TARGET="$macos_deployment_target" xcrun swiftc "${swift_args[@]}" \
        -g -module-name PackOBFTests \
        -Xlinker -rpath -Xlinker '@executable_path/PackOBF.app/Contents/Frameworks' \
        "$platform_dir/Sources/Optimizer.swift" "$platform_dir/Sources/PackModel.swift" \
        "$platform_dir/Tests/OptimizationTest.swift" -o "$build_dir/PackOBFTests"
    "$build_dir/PackOBFTests"
fi
