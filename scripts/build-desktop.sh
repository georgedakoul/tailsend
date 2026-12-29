#!/usr/bin/env bash
# Builds the installers for the system it runs on into dist-desktop/, under names that stay the same
# from one version to the next, because the website links to them.
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -s)" in
  Linux) platform=linux types=(deb appimage) ;;
  Darwin) platform=macos types=(dmg) ;;
  *) platform=windows types=(nsis) ;;
esac

out=dist-desktop
rm -rf "$out" "target/$out"
arguments=(--platform "$platform" --features desktop --release --out-dir "$PWD/target/$out")
for type in "${types[@]}"; do arguments+=(--package-types "$type"); done
(cd crates/app && dx bundle "${arguments[@]}")

name=$platform
if [[ $platform == macos ]]; then name=macos-$(uname -m | sed 's/x86_64/intel/; s/arm64/apple/'); fi
mkdir -p "$out"
for type in "${types[@]}"; do
  case $type in
    appimage) extension=AppImage ;;
    nsis) extension=exe ;;
    *) extension=$type ;;
  esac
  cp "$(find "target/$out" -maxdepth 2 -name "*.$extension" | head -1)" "$out/tailsend-$name.$extension"
done

# WebKit starts helper programs from the folder of the system it was built on, which only Debian and
# its relatives have. So the AppImage carries them, and the library looks for them beside itself.
complete_appimage() {
  local image=$1 work helpers=lib/x86_64-linux-gnu/webkit2gtk-4.1
  work=$(mktemp -d)
  (cd "$work" && "$image" --appimage-extract >/dev/null)
  local root=$work/squashfs-root
  mkdir -p "$root/usr/$helpers"
  cp -r "/usr/$helpers"/{WebKitGPUProcess,WebKitNetworkProcess,WebKitWebProcess,injected-bundle} "$root/usr/$helpers/"
  patchelf --set-rpath '$ORIGIN/../..' "$root/usr/$helpers"/WebKit*Process
  # "/usr/" and "././/" are equally long, and AppRun starts everything from the image's own usr.
  sed -i "s|/usr/$helpers|././/$helpers|g" "$root"/usr/lib/libwebkit2gtk-4.1.so.0
  # The system's graphics driver only works with the system's own Wayland libraries.
  rm -f "$root"/usr/lib/libwayland-*
  rm "$root/AppRun"
  cat > "$root/AppRun" <<'RUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
for file; do
  shift
  [ -e "$file" ] && file=$(readlink -f "$file")
  set -- "$@" "$file"
done
cd "$here/usr" && exec ./bin/tailsend "$@"
RUN
  chmod +x "$root/AppRun"
  mksquashfs "$root" "$work/files" -root-owned -noappend -comp xz -quiet >/dev/null
  head -c "$("$image" --appimage-offset)" "$image" > "$work/image"
  cat "$work/files" >> "$work/image"
  install -m755 "$work/image" "$image"
  rm -rf "$work"
}
# The bundler may store the program as a sparse file, which dpkg refuses to unpack, and it names no
# maintainer.
complete_deb() {
  local package=$1 work
  work=$(mktemp -d)
  dpkg-deb -R "$package" "$work/root"
  sed -i 's|^Maintainer: .*|Maintainer: Georgios Damianos Koulouris <https://github.com/georgedakoul/tailsend>|' "$work/root/DEBIAN/control"
  dpkg-deb --root-owner-group -Zxz -b "$work/root" "$package" >/dev/null
  rm -rf "$work"
}
# A Mac ends a program that uses Bluetooth without saying why. The bundler would take an Info.plist of
# ours in place of its own instead of adding to it, so the reason goes in here, and then the app needs
# a new signature: without a valid one the download counts as damaged.
complete_dmg() {
  local image=$1 work
  work=$(mktemp -d)
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/old" "$image"
  mkdir "$work/new"
  cp -R "$work"/old/*.app "$work/new/"
  hdiutil detach -quiet "$work/old"
  local plist
  plist=$(ls "$work"/new/*.app/Contents/Info.plist)
  /usr/libexec/PlistBuddy -c "Add :NSBluetoothAlwaysUsageDescription string TailSend uses Bluetooth to find people nearby, only while you are visible to them." "$plist"
  # Lets the website hand a link to the app. Windows and Linux learn it from the app or its package.
  /usr/libexec/PlistBuddy \
    -c "Add :CFBundleURLTypes array" \
    -c "Add :CFBundleURLTypes:0 dict" \
    -c "Add :CFBundleURLTypes:0:CFBundleURLName string dev.koulouris.tailsend" \
    -c "Add :CFBundleURLTypes:0:CFBundleURLSchemes array" \
    -c "Add :CFBundleURLTypes:0:CFBundleURLSchemes:0 string tailsend" "$plist"
  /usr/libexec/PlistBuddy -c "Print" "$plist"
  codesign --force --deep --sign - "$work"/new/*.app
  codesign --verify --deep --strict "$work"/new/*.app
  ln -s /Applications "$work/new/Applications"
  hdiutil create -quiet -ov -volname TailSend -srcfolder "$work/new" -format UDZO "$image"
  rm -rf "$work"
}
if [[ $platform == macos ]]; then complete_dmg "$PWD/$out/tailsend-$name.dmg"; fi
if [[ $platform == linux ]]; then
  complete_deb "$PWD/$out/tailsend-linux.deb"
  complete_appimage "$PWD/$out/tailsend-linux.AppImage"
fi
ls -l "$out"
