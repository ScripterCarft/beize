#!/bin/bash
# Makes the vendor of the smoke test's app (desktop/vendor.rs): two versions
# in an APT repository each, signed with a key made here and then thrown away.
# What it makes lies in the repository, so the test needs neither GnuPG nor
# dpkg. Run it by hand, in this directory, to change the app.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GNUPGHOME=$work/gnupg SOURCE_DATE_EPOCH=1767225600
mkdir -m 700 "$GNUPGHOME"
for who in vendor stranger; do
    gpg --batch --quiet --passphrase '' --quick-generate-key "$who@example.org" ed25519 sign never
done
gpg --batch --export vendor@example.org > test-app.gpg

for version in 1.0 1.1; do
    deb=$work/$version
    mkdir -p "$deb"/{DEBIAN,opt/test/app,usr/bin}
    printf 'Package: test-app\nVersion: %s\nArchitecture: amd64\nMaintainer: x\nDescription: x\n' \
        "$version" > "$deb/DEBIAN/control"
    # Neither may ever run or arrive.
    printf '#!/bin/sh\ntouch /var/lib/vendor-script-ran\n' > "$deb/DEBIAN/postinst"
    printf '#!/bin/sh\n' > "$deb/usr/bin/vendor-elsewhere"
    chmod 755 "$deb/DEBIAN/postinst" "$deb/usr/bin/vendor-elsewhere"
    sed "s/@VERSION@/$version/" run.sh > "$deb/opt/test/app/run"
    chmod 6755 "$deb/opt/test/app/run"
    cp ../../../../../../../os/beize-draw/gtk/gtk-3.0/maximize@2.png "$deb/opt/test/app/icon_32.png"
    rm -rf "$version"
    mkdir "$version"
    file=test-app_$version.deb
    dpkg-deb --root-owner-group -Zxz --build "$deb" "$version/$file" > /dev/null
    size=$(stat -c %s "$version/$file")
    sum=$(sha256sum "$version/$file" | cut -d' ' -f1)
    printf 'Package: test-app\nVersion: %s\nArchitecture: amd64\nFilename: %s\nSize: %s\nSHA256: %s\n' \
        "$version" "$file" "$size" "$sum" > "$version/Packages"
    {
        printf 'Suite: stable\nCodename: stable\nSHA256:\n'
        printf ' %s %s main/binary-amd64/Packages\n' \
            "$(sha256sum "$version/Packages" | cut -d' ' -f1)" "$(stat -c %s "$version/Packages")"
    } > "$work/Release"
    gpg --batch --quiet --local-user vendor@example.org --clearsign -o "$version/InRelease" "$work/Release"
    [ "$version" = 1.0 ] || gpg --batch --quiet --local-user stranger@example.org --clearsign \
        -o "$version/InRelease-stranger" "$work/Release"
done
