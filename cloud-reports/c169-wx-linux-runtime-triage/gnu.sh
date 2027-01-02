#!/bin/sh
# Build unpatched upstream in an empty directory as a regular user.
set -eu
archive=${1:?supply coreutils-9.4.tar.xz}
digest=ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52
printf '%s  %s\n' "$digest" "$archive" | sha256sum -c -
test ! -e coreutils-9.4
tar xf "$archive"
cd coreutils-9.4
./configure --disable-nls --without-selinux
make -j4
src/cp --version
