#!/bin/bash
# build-satch.sh: build/Atelier.satch, Atelier with the whole SDK in it, for a MAN that has
# neither. SATCHEL_KEY: MAN Corporation's key (only its signature may have this id).
# TOOLS=folder: what ../satchel-sdk/toolchain.sh made, to not fetch it again.
set -euo pipefail; cd "$(dirname "$0")"; SDK=$(realpath ../satchel-sdk)
export SATCHEL_KEY=${SATCHEL_KEY:-$HOME/.config/satchel/mancorporation.key}
[ -f "$SATCHEL_KEY" ] || { echo "The key $SATCHEL_KEY is missing."; exit 1; }
# Always the same place: another one would compile everything again.
W=$(realpath -m "${CARGO_TARGET_DIR:-target}/stage"); rm -rf "$W"; mkdir -p "$W"
"$SDK/stage.sh" "$W/sdk" ${TOOLS:+"$TOOLS"}
# An SDK in the place Atelier will have it, also for building Atelier itself.
export SATCHEL_SDK_TOOLS="$W/sdk/tools"
rm -rf resources; mkdir -p resources/icons
tar --sort=name --owner=0 --group=0 --mtime=@0 -C "$W" -cf resources/sdk.tar --transform 's,^sdk/,,' sdk/tools sdk/library
sha256sum resources/sdk.tar | cut -c1-16 > resources/sdk.version
cp -r data/icons/hicolor resources/icons/
./notices.py resources/THIRD-PARTY
cp data/icons/hicolor/256x256/apps/com.mancorporation.Atelier.png icon.png
unset PKG_CONFIG_PATH PKG_CONFIG_SYSROOT_DIR RUSTFLAGS
cargo run -q --release --manifest-path "$SDK/Cargo.toml" -p satchel-cli -- build
ls -l build/Atelier.satch
