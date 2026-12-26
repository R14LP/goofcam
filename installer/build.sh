#!/bin/sh
# Builds dist/GoofcamSetup-*.exe. Run from Git Bash: sh installer/build.sh
set -e
cd "$(dirname "$0")/.."
# Panic messages carry source paths. Without this they would show the name of whoever built it.
export GOOFCAM_PACKAGE=1
sep=$(printf '\037')
root=$(cygpath -w "$PWD")
home=$(cygpath -w "$HOME")
hide="--remap-path-prefix=$home=home$sep--remap-path-prefix=$root=goofcam"
export CARGO_ENCODED_RUSTFLAGS="$hide"
# One after the other, so the editor's extra picture formats stay out of the program itself.
cargo build --release -p goofcam "$@"
cargo build --release -p goofcam-editor "$@"
# This part runs inside a Windows service, so it carries its own C++ runtime.
(cd vendor/virtualcam && CARGO_ENCODED_RUSTFLAGS="$hide$sep-Ctarget-feature=+crt-static" cargo +stable-x86_64-pc-windows-msvc build --release -p virtualcam-mf --target-dir ../../target/vcam "$@")
rm -rf dist/stage
mkdir -p dist/stage/camera
cp target/release/goofcam.exe target/release/goofcam-editor.exe dist/stage/
cp target/vcam/release/virtualcam_mf.dll dist/stage/camera/
cp -r assets/effects dist/stage/effects
cp assets/goofcam.ico dist/stage/
if grep -a -i -l -F "$home" dist/stage/*.exe dist/stage/camera/*.dll; then
  echo "these files still contain $home" >&2
  exit 1
fi
crt=$(ls -d "/c/Program Files"*"/Microsoft Visual Studio/"*/*/VC/Redist/MSVC/*/x64/*.CRT | tail -1)
for f in msvcp140 msvcp140_1 vcruntime140 vcruntime140_1; do cp "$crt/$f.dll" dist/stage/; done
python tools/make_notices.py dist/stage/THIRD-PARTY.txt
for iscc in "$LOCALAPPDATA/Programs/Inno Setup 6/ISCC.exe" "/c/Program Files (x86)/Inno Setup 6/ISCC.exe"; do [ -f "$iscc" ] && break; done
"$iscc" //Qp installer/goofcam.iss
ls -la dist/*.exe
