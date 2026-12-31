#!/bin/sh
# Extract supplemental references to a separate directory. System GNU tools
# always come from /usr/bin. No system installation or change to PATH.
set -eu
dest="${1:?usage: sh refs.sh DIRECTORY}"
mkdir -p "$dest"
cd "$dest"

extract_reference() {
    target=$1
    digest=$2
    url=$3
    file=${url##*/}
    if [ ! -f "$file" ]; then
        curl --fail --location --show-error --silent --output "$file" "$url"
    fi
    printf '%s  %s\n' "$digest" "$file" | sha256sum --check -
    dpkg-deb --field "$file" Package Version
    dpkg-deb --extract "$file" "$target"
}

debian=https://deb.debian.org/debian/pool/main
ubuntu=https://archive.ubuntu.com/ubuntu/pool/main
extract_reference oracle bf9888552d2f5dac61a3d434252af30a7619bfad1152d2a3c73bcf4b3be74526 \
    "$debian/u/util-linux/bsdextrautils_2.41.5-0+deb13u1_amd64.deb"
extract_reference oracle 057e1b68f5a651c5485ff0d013da9d0f47c32db4d3527d51e091036f007c7b17 \
    "$debian/v/vim/xxd_9.1.1230-2+deb13u2_amd64.deb"
extract_reference old 61038f857e346e8500adf53a2a0a20859f4d3a3b51570cc876b153a2d51a3091 \
    "$debian/c/coreutils/coreutils_9.1-1_amd64.deb"
extract_reference pinned 0d19c3e94f04ff1aafde46701fe1783da0a068a4904adc3794c30140f1aaeb8f \
    "$ubuntu/c/coreutils/coreutils_9.4-3ubuntu6_amd64.deb"
extract_reference pinned 1f820bbda0bcb79ba354b76b90823768117a0b400235d117c2527fd0ec9e1e89 \
    "$ubuntu/u/util-linux/bsdextrautils_2.39.3-9ubuntu6_amd64.deb"
