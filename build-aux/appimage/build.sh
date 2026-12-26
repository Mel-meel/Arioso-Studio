#!/bin/bash
# This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
# It comes with no warranty.
# If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

# Makes an AppImage of Arioso Studio: one file that starts the studio on most Linux systems, with nothing to install.
# From the folder of the studio:
#
#     build-aux/appimage/build.sh
#
# The file is written in target/appimage.
#
# The AppImage needs a system that is as recent as the system that makes it, or more recent.
# So make the AppImage that you give to others on an old system: Ubuntu 24.04 is the oldest one that has the GTK that the studio needs.
# On that system, these packages are needed, and Rust:
#
#     libgtk-4-dev libasound2-dev gcc pkg-config squashfs-tools curl adwaita-icon-theme librsvg2-common libglib2.0-bin

set -euo pipefail
cd "$(dirname "$0")/../.."

ID=org.arioso_audio.Studio
ARCH=$(uname -m)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=target/appimage
APP=$OUT/AppDir
FILE=$OUT/Arioso_Studio-$VERSION-$ARCH.AppImage

# The small program at the start of each AppImage, which opens the rest of the file.
# It is always the same version, and its checksum is checked.
RUNTIME=20251108
case $ARCH in
    x86_64) SUM=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    *) echo "This script does not know the start program for $ARCH." >&2; exit 1 ;;
esac

# The libraries that must come from the system where the studio runs.
# They go with its C library, its drivers, its window system or its sound system.
# Other copies of them would not work with the drivers of that system.
FROM_THE_SYSTEM='^(ld-linux.*|lib(c|m|dl|rt|pthread|resolv|gcc_s|stdc\+\+|z|expat|asound|drm|gbm|vulkan|GL|EGL|GLX|GLdispatch|OpenGL|X11|X11-xcb|xcb|wayland-client|udev|systemd))\.so.*$'

mkdir -p "$OUT"
rm -rf "$APP"
mkdir -p "$APP"/usr/{bin,lib,share/licenses}

# The program looks for its libraries beside itself first.
# This is written in the program, and not said in LD_LIBRARY_PATH, so that the programs that the studio starts are not changed.
cargo rustc --release --locked --bin arioso-studio -- \
    -C link-arg='-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib'
install -m755 "${CARGO_TARGET_DIR:-target}/release/arioso-studio" "$APP/usr/bin/"

# Copies the libraries that these files need, and the libraries that those need.
copy_libraries() {
    local missing
    missing=$(ldd "$@" | grep 'not found' || true)
    if [ -n "$missing" ]; then
        echo "Some libraries are missing: $missing" >&2
        exit 1
    fi
    ldd "$@" | awk '$2 == "=>" && $3 ~ /^\// { print $3 }' | sort -u | while read -r library; do
        if ! [[ $(basename "$library") =~ $FROM_THE_SYSTEM ]]; then
            echo "$library" >> "$OUT/copied"
            install -m644 "$(readlink -f "$library")" "$APP/usr/lib/$(basename "$library")"
        fi
    done
}
: > "$OUT/copied"
copy_libraries "$APP/usr/bin/arioso-studio"

# What reads the pictures, above all the icons in SVG.
# The list of the readers names each reader without its folder, so that it is found beside the other libraries.
LOADERS=$(pkg-config --variable=gdk_pixbuf_moduledir gdk-pixbuf-2.0)
QUERY=$(pkg-config --variable=gdk_pixbuf_query_loaders gdk-pixbuf-2.0 || true)
SVG=$LOADERS/libpixbufloader-svg.so
[ -e "$SVG" ] || SVG=$LOADERS/libpixbufloader_svg.so
if [ -e "$SVG" ] && [ -x "$QUERY" ]; then
    echo "$SVG" >> "$OUT/copied"
    install -m644 "$SVG" "$APP/usr/lib/"
    copy_libraries "$SVG"
    "$QUERY" "$SVG" | sed "s|^\"$LOADERS/|\"|" > "$APP/usr/lib/loaders.cache"
fi

# The settings that GTK reads, the icons of its theme, and the files of the studio.
SCHEMAS=$APP/usr/share/glib-2.0/schemas
mkdir -p "$SCHEMAS" "$APP/usr/share/icons/Adwaita"
cp /usr/share/glib-2.0/schemas/org.gtk.gtk4.*.xml "$SCHEMAS/"
glib-compile-schemas --strict "$SCHEMAS"
cp -r /usr/share/icons/Adwaita/{index.theme,symbolic} "$APP/usr/share/icons/Adwaita/"
# The reader of pictures recognises an SVG file with this list of the types of files.
install -Dm644 /usr/share/mime/mime.cache "$APP/usr/share/mime/mime.cache"
install -Dm644 "data/$ID.desktop" "$APP/usr/share/applications/$ID.desktop"
install -Dm644 "data/$ID.metainfo.xml" "$APP/usr/share/metainfo/$ID.metainfo.xml"
cp -r data/icons/hicolor "$APP/usr/share/icons/"
cp "data/$ID.desktop" "data/icons/hicolor/scalable/apps/$ID.svg" "$APP/"
ln -s "$ID.svg" "$APP/.DirIcon"
install -m755 build-aux/appimage/AppRun "$APP/AppRun"

# The licence of the studio, and the licence of each package that a file was copied from.
install -m644 LICENSE "$APP/usr/share/licenses/arioso-studio"
printf '%s\n' /usr/share/icons/Adwaita/index.theme /usr/share/mime/packages/freedesktop.org.xml >> "$OUT/copied"
sort -u "$OUT/copied" | while read -r file; do
    file=$(readlink -f "$file")
    if command -v dpkg-query > /dev/null; then
        package=$(dpkg-query -S "$file" "/usr${file#/usr}" "${file#/usr}" 2> /dev/null | head -1 | cut -d: -f1 || true)
        from=/usr/share/doc/$package/copyright
    else
        package=$(rpm -qf --qf '%{NAME}\n' "$file" | head -1)
        from=/usr/share/licenses/$package
    fi
    if [ -n "$package" ] && [ -e "$from" ]; then
        rm -rf "$APP/usr/share/licenses/$package"
        cp -rL "$from" "$APP/usr/share/licenses/$package"
    else
        echo "No licence was found for $file." >&2
    fi
done

if ! echo "$SUM  $OUT/runtime" | sha256sum --check --status 2> /dev/null; then
    curl --fail --silent --show-error --location --output "$OUT/runtime" \
        "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME/runtime-$ARCH"
    echo "$SUM  $OUT/runtime" | sha256sum --check --quiet
fi
rm -f "$OUT/files" "$FILE"
mksquashfs "$APP" "$OUT/files" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$OUT/runtime" "$OUT/files" > "$FILE"
chmod 755 "$FILE"
rm "$OUT/files" "$OUT/copied"

needs=$(find "$APP/usr" -type f \( -name 'arioso-studio' -o -name '*.so*' \) -exec grep -aoh 'GLIBC_2\.[0-9]*' {} + | sort -Vu | tail -1)
echo "$FILE ($(du -h "$FILE" | cut -f1)), for systems with ${needs/_/ } or later"
